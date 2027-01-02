//! The programs that can open a file, for "Open with".

use crate::deeds::say;
use kit::address::Choice;
use kit::apps::{self, App};
use kit::popup::{Item, More};
use kit::window::pass;
use kit::{defaults, kinds, Sprite, Win};
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The numbers of the menu's entries.
const FIRST: u32 = 60;
const MOST: usize = 16;
const OTHER: u32 = FIRST + MOST as u32;
const PICTURE: i32 = 16;
/// What the description of this program is called.
const OWN: &str = "ksuite-kfiles";

thread_local!(static FOUND: RefCell<Vec<App>> = const { RefCell::new(Vec::new()) });

/// The entry with a menu of the programs for these files, and our question for any other.
pub fn entry(files: &[PathBuf]) -> Option<Item> {
    let file = files.first()?.clone();
    let mut entry = Item::new(0, "Open with");
    entry.more = More::Later(Box::new(move || {
        let mut found = able(&kinds::of(&file));
        found.truncate(MOST);
        let programs = found.iter().zip(FIRST..).map(|(app, id)| Item { picture: kit::icon::of_app(app, PICTURE), ..Item::new(id, &app.name) });
        let items = programs.chain((!found.is_empty()).then(Item::line)).chain([Item::new(OTHER, "Something else\u{2026}").glyph("\u{E712}")]).collect();
        FOUND.set(found);
        items
    }));
    Some(entry)
}

/// Opens the files with the program behind this entry. Returns false if it is none of these.
pub fn picked(win: Win, id: u32, files: &[PathBuf]) -> bool {
    if let (OTHER, [file, ..]) = (id, files) {
        ask(file);
        return true;
    }
    let app = FOUND.with_borrow(|found| id.checked_sub(FIRST).and_then(|at| found.get(at as usize)).cloned());
    let Some(app) = app else { return false };
    start_app(win, &app, files);
    true
}

/// Asks in a window of its own what opens this file.
pub fn ask(file: &Path) {
    let _ = std::env::current_exe().and_then(|own| kit::begin(Command::new(own).arg("--with").arg(file)));
}

/// Returns whether it began.
pub fn start_app(win: Win, app: &App, files: &[PathBuf]) -> bool {
    app.start(files, pass(win, &app.id).as_deref()).is_ok()
}

/// A program to open a file with.
#[derive(Clone)]
pub enum Program {
    Known(Box<App>),
    /// Somebody picked its file, and nobody else knows it.
    File(PathBuf),
}

impl Program {
    pub fn called(&self) -> String {
        match self {
            Self::Known(app) => app.name.clone(),
            Self::File(file) => file.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        }
    }

    pub fn picture(&self, size: i32) -> Option<Sprite> {
        match self {
            Self::Known(app) => kit::icon::of_app(app, size),
            Self::File(file) => kit::icon::of_program(&file.to_string_lossy(), size),
        }
    }

    pub fn open(&self, win: Win, file: &Path) -> bool {
        match self {
            Self::Known(app) => start_app(win, app, &[file.into()]),
            Self::File(program) => start(program, &file.to_string_lossy()),
        }
    }

    /// How the suite remembers it for addresses of a kind.
    pub fn choice(&self, _: &str) -> Option<Choice> {
        Some(match self {
            Self::Known(app) => Choice::Class(app.id.clone()),
            Self::File(file) => Choice::File(file.display().to_string()),
        })
    }

    /// Has files of this kind opened by this program from now on. Returns whether it holds.
    pub fn always(&self, kind: &str) -> bool {
        let id = match self {
            Self::Known(app) => Some(app.id.clone()),
            Self::File(file) => describe(file).ok(),
        };
        id.is_some_and(|id| defaults::choose(&named(kind), &id).is_ok())
    }
}

/// Writes down for all desktops how a program opens files that nobody knows so far. Returns the name for that.
fn describe(program: &Path) -> std::io::Result<String> {
    let name = program.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let id = format!("userapp-{}", name.replace(|letter: char| !letter.is_ascii_alphanumeric(), "_"));
    let folder = kit::homes::own_data().join("applications");
    let command = program.to_string_lossy().replace('\\', "\\\\\\\\").replace('"', "\\\\\"").replace('%', "%%");
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join(format!("{id}.desktop")), format!("[Desktop Entry]\nType=Application\nName={name}\nExec=\"{command}\" %f\nNoDisplay=true\n"))?;
    Ok(id)
}

/// What decides which programs open a file.
pub fn kind_of(file: &Path) -> String {
    kinds::of(file)
}

/// Whether a kind is one of files and not of addresses.
pub fn is_of_files(kind: &str) -> bool {
    kind.starts_with('.') || kind.contains('/')
}

/// The same as the desktops write it: an ending, the beginning of an address or what it is already.
fn named(kind: &str) -> String {
    match kind {
        _ if kind.starts_with('.') => kinds::of_name(&format!("a{kind}")).unwrap_or(kinds::ANYTHING).into(),
        _ if kind.contains('/') => kind.into(),
        _ => format!("x-scheme-handler/{kind}"),
    }
}

/// What all files of a kind are called, such as "PNG images".
pub fn those(kind: &str) -> String {
    match kinds::words(&named(kind)) {
        Some(words) if words.ends_with('s') => words,
        Some(words) => words + "s",
        None => "such files".into(),
    }
}

/// Whether a program can be set for all files of a kind.
pub fn can_keep(_: &str) -> bool {
    true
}

pub fn regret(_: &str, _: bool) {
    say("Only this once", "Your choice could not be written down. There may be no room left in your own folder.");
}

/// Asks for the file of a program.
pub fn look(win: Win) -> Option<PathBuf> {
    let near = Path::new("/usr/bin/program");
    let wish = kpick::files::Wish { mode: "open", title: "Choose a program", near: Some(near), name: "", types: &[("All files", "*")], kind: 0 };
    let program = wish.ask(win.hwnd).pop()?;
    if runs(&program) {
        return Some(program);
    }
    say("That is no program", "It is a file like others. Programs are often in /usr/bin and /opt.");
    None
}

/// Whether a file may be started.
pub fn runs(file: &Path) -> bool {
    file.metadata().is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
}

/// Starts a program with a file or an address as its only word.
pub fn start(program: &Path, with: &str) -> bool {
    let folder = Path::new(with).parent().filter(|folder| folder.is_dir()).or(program.parent());
    apps::launch(&[program.to_string_lossy().into_owned(), with.into()], folder, None).is_ok()
}

/// Opens an address with the program of this name, or with what the desktop has for it.
pub fn hand_over(address: &str, class: Option<&str>) -> bool {
    let app = match class {
        Some(id) => apps::by_id(id),
        None => address.split_once(':').and_then(|(kind, _)| able(&format!("x-scheme-handler/{}", kind.to_lowercase())).into_iter().next()),
    };
    match app {
        Some(app) => app.start(&[address.into()], None).is_ok(),
        None => class.is_none() && {
            kit::open(address);
            true
        },
    }
}

/// The programs of this PC, by what they say about a kind of file.
#[derive(Default)]
pub struct Programs {
    pub able: Vec<Program>,
    /// Those that say nothing.
    pub others: Vec<Program>,
    /// Those that name what they open, and this is not among it.
    pub unable: Vec<Program>,
}

pub fn all(kind: &str) -> Programs {
    let able = able(&named(kind));
    let known = |apps: Vec<App>| apps.into_iter().map(|app| Program::Known(Box::new(app))).collect();
    if !is_of_files(kind) {
        return Programs { able: known(able), ..Programs::default() };
    }
    let rest = apps::all().iter().filter(|app| app.is_shown && app.id != OWN && !able.iter().any(|other| other.id == app.id)).cloned().collect::<Vec<_>>();
    let (others, unable) = rest.into_iter().partition(|app| app.takes_files() && app.kinds.is_empty());
    Programs { able: known(able), others: known(others), unable: known(unable) }
}

/// The one that opens this kind now and those that say they can. Files itself is one for folders and archives only.
pub fn able(kind: &str) -> Vec<App> {
    let mut all = defaults::of(kind);
    all.retain(|app| app.id != OWN || app.kinds.iter().any(|own| own == kind));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_written_as_desktops_do() {
        assert_eq!(["mailto", "image/png", ".no such ending"].map(named), ["x-scheme-handler/mailto", "image/png", kinds::ANYTHING]);
        assert!(is_of_files(".mp4") && is_of_files("video/mp4") && !is_of_files("mailto"));
    }
}
