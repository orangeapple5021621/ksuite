//! What the desktop around it does for Files: menus, the clipboard, drags and the programs for files.

pub use super::drives::{drives, follow, is_asleep, wake};

use super::engine::weigh;
use super::openers::{self, runs};
use super::{bin, drives as plugged};
use crate::deeds::{new_document, new_folder, new_text, open_terminal, say, Picked, SharedDrops};
use crate::{archive, history, unpack, work};
use kit::apps::{self, App};
use kit::dialog::Card;
use kit::popup::{self, Item};
use kit::window::{self, Drag, Fall, FILES};
use kit::{kinds, uri, Align, Canvas, Dialog, Rect, Style, Text, Win};
use std::cell::Cell;
use std::fs::Permissions;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::WM_TIMER;

/// Nobody here writes folders as anything else than their path.
pub enum Address {}

/// Shows what there is to know about files: `kfiles --about FILE...`
pub const ABOUT: &str = "--about";

/// How the desktops say that files were copied, and whether they are to be moved.
const COPIED: &str = "x-special/gnome-copied-files";
const IS_CUT: &str = "application/x-kde-cutselection";

/// Runs "copy", "cut", "delete" or "properties" on files.
pub fn command(win: Win, paths: &[PathBuf], verb: &str, forever: bool) {
    match verb {
        "copy" | "cut" => copy(paths, verb == "cut"),
        "delete" => work::delete(win, paths.to_vec(), forever),
        "properties" => about(paths),
        _ => {}
    }
}

fn copy(paths: &[PathBuf], is_cut: bool) {
    let links: Vec<String> = paths.iter().map(|path| uri::of_path(path)).collect();
    let word = if is_cut { "cut" } else { "copy" };
    let names = paths.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>().join("\n");
    let mut all = vec![(COPIED, format!("{word}\n{}", links.join("\n"))), (FILES, uri::of_paths(paths)), (window::TEXT, names)];
    all.extend(is_cut.then(|| (IS_CUT, "1".into())));
    window::copy_as(all.into_iter().map(|(kind, text)| (kind, text.into_bytes())).collect());
}

/// The files on the clipboard, and whether they are to be moved.
fn copied() -> Option<(Vec<PathBuf>, bool)> {
    let text = |kind: &str| window::paste_first(&[kind]).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let (paths, is_cut) = match text(COPIED) {
        Some(list) => (uri::to_paths(&list), list.starts_with("cut")),
        None => (uri::to_paths(&text(FILES)?), text(IS_CUT).is_some_and(|mark| mark.starts_with('1'))),
    };
    (!paths.is_empty()).then_some((paths, is_cut))
}

pub fn can_paste() -> bool {
    window::on_clipboard().iter().any(|kind| kind == COPIED || kind == FILES)
}

/// Brings what was copied or cut into a folder.
pub fn paste(_: Win, folder: &Path) {
    let Some((paths, is_cut)) = copied() else { return };
    work::bring_aside(paths, folder.into(), is_cut);
    if is_cut {
        window::copy_as(Vec::new());
    }
}

/// Lets the user drag files out of the window; returns when they are dropped.
pub fn drag(win: Win, paths: &[PathBuf]) {
    window::drag(win, paths, picture(paths).as_ref());
}

/// The first of the files, and how many there are.
fn picture(paths: &[PathBuf]) -> Option<Canvas> {
    const SIDE: f32 = 64.0;
    const ICON: f32 = 48.0;
    let first = paths.first()?.to_string_lossy();
    let scale = window::work_at(window::pointer()).1;
    let real = (SIDE * scale).round() as i32;
    let icon = kit::icon::thumbnail(&first, (ICON * scale) as i32).or_else(|| kit::icon::load(&first, (ICON * scale) as i32))?;
    let mut canvas = Canvas::with_margin(real, real, 0, scale);
    canvas.sprite(&icon, Rect::new(0.0, 0.0, ICON, ICON), 0.85);
    if paths.len() > 1 {
        let count = paths.len().to_string();
        let wide = (count.len() as f32 * 7.0 + 12.0).max(20.0);
        let badge = Rect::new(SIDE - wide, ICON - 12.0, wide, 20.0);
        canvas.fill(badge, 10.0, kit::theme::accent());
        Text::new().draw(&mut canvas, &count, Style::ui(11.0, 600), badge.centre(), Align::Centre, kit::theme::WHITE);
    }
    Some(canvas)
}

/// What would come of letting go of files over this window, and where they would end up.
fn fate(drops: &SharedDrops, at: (f32, f32), paths: &[PathBuf]) -> (Option<PathBuf>, PathBuf, Fall) {
    let drops = drops.borrow();
    let spot = drops.areas.iter().find(|(area, _)| area.has(at.0, at.1)).map(|(_, path)| path.clone());
    let place = spot.clone().unwrap_or_else(|| drops.here.clone());
    let copies = window::key_down(VK_CONTROL);
    let stays = paths.iter().any(|path| *path == place || !copies && path.parent() == Some(&place));
    let fall = match () {
        _ if stays || archive::split(&place).is_some() || is_asleep(&place) => Fall::Nothing,
        _ if bin::is(&place) => Fall::Move,
        _ if copies || !window::key_down(VK_SHIFT) && !are_together(paths, &place) => Fall::Copy,
        _ => Fall::Move,
    };
    (spot, place, fall)
}

/// Whether files and a folder are on the same drive, so that moving them there takes no time.
fn are_together(paths: &[PathBuf], folder: &Path) -> bool {
    // Only folders are asked: where a drive lies over another, its files count as being on that one.
    let drive = |folder: &Path| folder.metadata().map(|about| about.dev()).ok();
    let to = drive(folder);
    to.is_some() && paths.first().and_then(|path| path.parent()).is_some_and(|from| drive(from) == to)
}

/// Accepts drops from anywhere and brings them to the folder they land on.
pub fn accept_drops(win: Win, drops: SharedDrops) {
    /// A file that is only on its way out must not make the list scroll.
    const PAUSE: Duration = Duration::from_millis(250);
    let at_end = Cell::new(None::<Instant>);
    let point_out = move |drops: &SharedDrops, spot: Option<PathBuf>| {
        if drops.borrow().over != spot {
            drops.borrow_mut().over = spot;
            win.redraw();
            win.post(WM_TIMER, 0, 0);
        }
    };
    window::take_drags(win, move |drag| match drag {
        Drag::Over { x, y, paths } => {
            let scrolls = drops.borrow().scrolls(x, y);
            at_end.set(scrolls.map(|_| at_end.get().unwrap_or_else(Instant::now)));
            if let Some((message, by)) = scrolls.filter(|_| at_end.get().is_some_and(|since| since.elapsed() > PAUSE)) {
                win.post(message, 0, by as isize);
            }
            let (spot, _, fall) = fate(&drops, (x, y), &paths);
            point_out(&drops, spot.filter(|_| fall != Fall::Nothing));
            fall
        }
        Drag::Gone => {
            point_out(&drops, None);
            Fall::Nothing
        }
        Drag::Fell { x, y, paths, how } => {
            let (_, place, fall) = fate(&drops, (x, y), &paths);
            point_out(&drops, None);
            match fall {
                Fall::Nothing => {}
                _ if bin::is(&place) => work::delete(win, paths.to_vec(), false),
                _ => work::bring_aside(paths.to_vec(), place, how == Fall::Move),
            }
            how
        }
    });
}

const TERMINAL: u32 = 90;
const PASTE: u32 = 91;
const UNDO: u32 = 92;
const NEW_FOLDER: u32 = 93;
const NEW_TEXT: u32 = 94;
const NEW_DOCUMENT: u32 = 95;
const SEND: u32 = 96;
const EJECT: u32 = 97;
const RUN: u32 = 98;
const OPEN: u32 = 99;
const CUT: u32 = 100;
const COPY: u32 = 101;
const RENAME: u32 = 102;
const DELETE: u32 = 103;
const PROPERTIES: u32 = 104;
const EMPTY: u32 = 105;
const SENDER: &str = "ksend.exe";

/// The menu of a folder itself.
fn of_folder(own: Vec<Item>) -> Vec<Item> {
    let new = vec![
        Item::new(NEW_FOLDER, "Folder").glyph("\u{E8B7}"),
        Item::new(NEW_TEXT, "Text document").glyph("\u{E8A5}"),
        Item::new(NEW_DOCUMENT, "Document").glyph("\u{E8A5}"),
    ];
    let mut all = own;
    all.extend(kit::sibling("kterm.exe").map(|_| Item::new(TERMINAL, "Open in Terminal").glyph("\u{E756}")));
    all.push(Item::new(PASTE, "Paste").glyph("\u{E77F}").keys("Ctrl+V").off(!can_paste()));
    all.extend(history::name().map(|name| Item::new(UNDO, name).glyph("\u{E7A7}").keys("Ctrl+Z")));
    all.extend([Item::new(0, "New").glyph("\u{E710}").with(new), Item::line(), Item::new(PROPERTIES, "Properties").glyph("\u{E946}").keys("Alt+Enter")]);
    all
}

/// The menu of files, folders and drives.
fn of_files(paths: &[PathBuf], own: Vec<Item>) -> Vec<Item> {
    let folder = Some(&paths[0]).filter(|path| paths.len() == 1 && path.is_dir());
    let mut all = vec![Item::new(OPEN, "Open").glyph("\u{E8A7}").keys("Enter")];
    all.extend(own);
    if paths.iter().any(|path| bin::is(path)) {
        all.push(Item::new(EMPTY, format!("Empty the {}", bin::NAME)).glyph("\u{E74D}"));
        return all;
    }
    if paths.iter().any(|path| is_asleep(path)) {
        return all;
    }
    if paths.iter().all(|path| path.is_file()) {
        all.extend(openers::entry(paths));
    }
    all.extend(Some(&paths[0]).filter(|path| paths.len() == 1 && is_script(path) && runs(path)).map(|_| Item::new(RUN, "Run in Terminal").glyph("\u{E768}")));
    all.extend(folder.filter(|_| kit::sibling("kterm.exe").is_some()).map(|_| Item::new(TERMINAL, "Open in Terminal").glyph("\u{E756}")));
    all.extend(unpack::entries(paths));
    all.extend(unpack::packs(paths));
    all.extend(Some(SENDER).filter(|sender| paths.iter().all(|path| path.is_file()) && kit::sibling(sender).is_some()).map(|_| Item::new(SEND, "Send to a phone").glyph("\u{E8EA}")));
    if let Some(drive) = folder.filter(|path| plugged::drives().iter().any(|drive| drive.path == **path)) {
        all.push(Item::new(PASTE, "Paste").glyph("\u{E77F}").keys("Ctrl+V").off(!can_paste()));
        all.push(Item::line());
        all.extend(plugged::goes(drive).then(|| Item::new(EJECT, "Eject").glyph("\u{F847}")));
    } else {
        all.extend([Item::line(), Item::new(CUT, "Cut").glyph("\u{E8C6}").keys("Ctrl+X"), Item::new(COPY, "Copy").glyph("\u{E8C8}").keys("Ctrl+C")]);
        all.extend(folder.filter(|_| can_paste()).map(|_| Item::new(PASTE, "Paste into it").glyph("\u{E77F}")));
        all.extend([Item::line(), Item::new(RENAME, "Rename").glyph("\u{E8AC}").keys("F2").off(paths.len() > 1), Item::new(DELETE, "Delete").glyph("\u{E74D}").keys("Del"), Item::line()]);
    }
    all.push(Item::new(PROPERTIES, "Properties").glyph("\u{E946}").keys("Alt+Enter"));
    all
}

/// Shows the menu and carries out what is picked, unless that is for the window to do. `before` runs in between.
pub fn menu(win: Win, folder: &Path, paths: &[PathBuf], at: POINT, own: Vec<Item>, before: &dyn Fn()) -> Picked {
    let picked = popup::show(win, at, if paths.is_empty() { of_folder(own) } else { of_files(paths, own) });
    before();
    let Some(id) = picked else { return Picked::Nothing };
    let place = paths.first().map_or(folder, PathBuf::as_path);
    let made = |path: std::io::Result<PathBuf>| path.map_or(Picked::Nothing, Picked::Made);
    let whole = [folder.to_path_buf()];
    match id {
        OPEN => return Picked::Open,
        RENAME => return Picked::Rename,
        NEW_FOLDER => return made(new_folder(folder)),
        NEW_TEXT => return made(new_text(folder)),
        NEW_DOCUMENT => return made(new_document(folder)),
        TERMINAL => open_terminal(place),
        PASTE => paste(win, place),
        UNDO => work::undo(win, false),
        SEND => _ = kit::sibling(SENDER).map(|sender| kit::begin(Command::new(sender).args(paths))),
        EJECT => plugged::eject(place),
        RUN => run_in_terminal(place),
        CUT => command(win, paths, "cut", false),
        COPY => command(win, paths, "copy", false),
        DELETE => command(win, paths, "delete", window::key_down(VK_SHIFT)),
        PROPERTIES => about(if paths.is_empty() { &whole } else { paths }),
        EMPTY => bin::empty(),
        _ if unpack::picked(id, paths) || openers::picked(win, id, paths) => {}
        _ => return Picked::Own(id as usize - 1),
    }
    Picked::Nothing
}

/// Every desktop has a switch of its own for that.
pub fn show_hidden_everywhere(_: bool) {}

/// Links lead where they lead without anybody's help.
pub fn target_of(_: &Path) -> Option<PathBuf> {
    None
}

fn is_program(kind: &str) -> bool {
    const PROGRAMS: [&str; 6] = ["application/x-executable", "application/x-pie-executable", "application/x-sharedlib", "application/vnd.appimage", "application/x-iso9660-appimage", "application/x-appimage"];
    PROGRAMS.contains(&kind)
}

fn is_script(file: &Path) -> bool {
    let mut head = [0; 2];
    std::fs::File::open(file).and_then(|mut file| std::io::Read::read_exact(&mut file, &mut head)).is_ok() && head == *b"#!"
}

fn run_in_terminal(script: &Path) {
    let (Some(terminal), Some(folder)) = (kit::sibling("kterm.exe"), script.parent()) else { return };
    let _ = kit::begin(Command::new(terminal).arg("-d").arg(folder).arg("-e").arg(script));
}

/// Opens a file with its program.
pub fn open(win: Win, path: &Path) {
    let kind = kinds::of(path);
    let called = path.file_name().unwrap_or_default().to_string_lossy();
    if path.extension().is_some_and(|ending| ending == "desktop") {
        if let Some(app) = app_in(path) {
            return start(win, &app, &[], &called);
        }
    }
    if is_program(&kind) && allow(path, &called) {
        let pass = window::pass(win, &called);
        if let Err(why) = apps::launch(&[path.to_string_lossy().into_owned()], path.parent(), pass.as_deref()) {
            say(&format!("“{called}” cannot be started"), &why.to_string());
        }
        return;
    }
    if is_program(&kind) {
        return;
    }
    match openers::able(&kind).first() {
        Some(app) => start(win, app, &[path.into()], &called),
        None => openers::ask(path),
    }
}

/// The program that a description on the desktop is for. One from who knows where is not started just so.
fn app_in(path: &Path) -> Option<App> {
    let app = apps::read(&path.file_stem()?.to_string_lossy(), path)?;
    let is_known = apps::all().iter().any(|known| known.program() == app.program() && known.name == app.name);
    (is_known || allow(path, &app.name)).then_some(app)
}

fn start(win: Win, app: &App, files: &[PathBuf], called: &str) {
    if !openers::start_app(win, app, files) {
        say(&format!("“{called}” cannot be opened"), &format!("{} did not start.", app.name));
    }
}

/// Whether a file may run as a program. What was downloaded may not until somebody says so.
fn allow(file: &Path, called: &str) -> bool {
    if runs(file) {
        return true;
    }
    let text = "It is a program, and nobody has allowed it to run yet. A program can do everything that you can do here. Allow it only if you know where it comes from.";
    let answer = Dialog::new(format!("Run “{called}”?"), text).note(file.display().to_string()).buttons(&["Allow and run", "Cancel"]).warns().ask(None);
    answer.button == 0 && match set_runs(file, true) {
        Ok(()) => true,
        Err(why) => {
            say("It cannot be allowed", &why.to_string());
            false
        }
    }
}

fn set_runs(file: &Path, on: bool) -> std::io::Result<()> {
    let rights = file.metadata()?.mode() & 0o7777;
    // Whoever may read it may also run it.
    let all = (rights & 0o444) >> 2;
    std::fs::set_permissions(file, Permissions::from_mode(if on { rights | all } else { rights & !0o111 }))
}

/// Shows what there is to know about files, in a window of its own.
fn about(paths: &[PathBuf]) {
    let _ = std::env::current_exe().and_then(|own| kit::begin(Command::new(own).arg(ABOUT).args(paths)));
}

/// The same in this one. Returns once it is closed.
pub fn show_about(paths: &[PathBuf]) {
    let Some(first) = paths.first() else { return };
    let size = counted(paths);
    if paths.len() > 1 {
        let folder = first.parent().unwrap_or(first).display().to_string();
        Dialog::new(format!("{} items", paths.len()), size).note(folder).buttons(&["Close"]).ask(None);
        return;
    }
    let Ok(own) = first.symlink_metadata() else { return say("It is gone", &first.display().to_string()) };
    let about = first.metadata().unwrap_or(own.clone());
    let kind = if about.is_dir() { "Folder".into() } else { kinds::words(&kinds::of(first)).unwrap_or_else(|| "File".into()) };
    let mut facts = vec![size, format!("Changed: {}", kit::date(kit::folder::changed(&about)))];
    facts.extend(std::fs::read_link(first).ok().map(|goal| format!("A link to {}", goal.display())));
    facts.extend((!about.is_dir()).then(|| openers::able(&kinds::of(first)).first().map(|app| format!("Opens with {}", app.name))).flatten());
    facts.push(rights(about.mode(), about.uid()));
    let shown = first.to_string_lossy();
    let picture = kit::icon::thumbnail(&shown, 48).or_else(|| kit::icon::load(&shown, 48));
    let name = first.file_name().map_or_else(|| shown.clone().into_owned(), |name| name.to_string_lossy().into_owned());
    let card = Card { picture, name: kind, about: facts.into_iter().map(|fact| (fact, false)).collect() };
    let can_run = about.is_file() && (is_script(first) || is_program(&kinds::of(first)));
    let mut dialog = Dialog::new(name, "").note(first.parent().unwrap_or(first).display().to_string()).cards([card]);
    if can_run {
        dialog = dialog.tick("May run as a program", runs(first));
    }
    let answer = dialog.buttons(&["Close"]).ask(None);
    if can_run && answer.ticked != runs(first) {
        if let Err(why) = set_runs(first, answer.ticked) {
            say("That cannot be changed", &why.to_string());
        }
    }
}

/// How much there is in files and folders, as far as it can be counted while somebody waits for it.
fn counted(paths: &[PathBuf]) -> String {
    const PATIENCE: Duration = Duration::from_secs(3);
    let start = Instant::now();
    let (mut bytes, mut files) = (0, 0);
    for path in paths {
        let (more, count) = weigh(path, &mut || start.elapsed() < PATIENCE);
        (bytes, files) = (bytes + more, files + count);
    }
    let much = if start.elapsed() < PATIENCE { kit::amount(bytes) } else { format!("More than {}", kit::amount(bytes)) };
    let has_folder = paths.iter().any(|path| path.is_dir());
    if has_folder { format!("{much} in {files} {}", if files == 1 { "file" } else { "files" }) } else { much }
}

fn rights(mode: u32, owner: u32) -> String {
    let whose = if owner == rustix::process::getuid().as_raw() { "Yours" } else if owner == 0 { "Belongs to the system" } else { "Belongs to somebody else" };
    let may = |shift: u32| match mode >> shift & 0o6 {
        6 => "read and change it",
        4 => "read it",
        2 => "change it",
        _ => "not open it",
    };
    format!("{whose}. All others may {}", may(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rights_are_said_in_words() {
        let own = rustix::process::getuid().as_raw();
        assert_eq!(rights(0o100644, own), "Yours. All others may read it");
        assert_eq!(rights(0o100600, own), "Yours. All others may not open it");
    }

    #[test]
    fn only_those_who_may_read_may_run() {
        let file = std::env::temp_dir().join(format!("kfiles runs {}", std::process::id()));
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&file, Permissions::from_mode(0o640)).unwrap();
        set_runs(&file, true).unwrap();
        assert!(runs(&file) && is_script(&file) && file.metadata().unwrap().mode() & 0o777 == 0o750);
        set_runs(&file, false).unwrap();
        assert!(!runs(&file) && file.metadata().unwrap().mode() & 0o777 == 0o640);
        std::fs::remove_file(file).unwrap();
    }
}
