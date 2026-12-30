//! What Windows starts for this user's folders, text files, and windows for saving and opening.
//! What was there before is written down, so everything can be given back.

use crate::apps;
use kit::registry::{self, USER};
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

const CLASSES: &str = r"Software\Classes";
/// Folders and drives, which get a verb of their own, so programs that add theirs do not take over.
const FOLDERS: [&str; 2] = ["Directory", "Drive"];
const BIN: &str = r"CLSID\{645FF040-5081-101B-9F08-00AA002F954E}";
/// What Windows starts for this user after signing in, instead of Explorer.
const SIGN_IN: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
const SHELL: &str = "Shell";
/// What Windows runs for Win+E.
const HOME: &str = r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
/// The classes that programs and the desktop ask for every folder window, and ours that Windows takes
/// instead. Only `TreatAs` works: users may not replace the program behind a class of the whole machine.
const FOLDER_WINDOWS: [&str; 2] = ["{75DFF2B7-6936-4C06-A8BB-676A7B00B24B}", "{682159D9-C321-47CA-B3F1-30E36B2EC8B9}"];
const OURS: &str = "{9F471958-D157-400F-A918-A6459F31605D}";
/// The windows in which programs save and open.
const DIALOGS: [&str; 2] = ["{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}", "{DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7}"];

/// How other programs ask for the snipping tool.
const SNIP_LINKS: [&str; 2] = ["ms-screenclip", "ms-screensketch"];

/// How keyboards and other programs ask for the calculator.
const CALCULATOR_LINKS: [&str; 2] = ["calculator", "ms-calculator"];

/// Kinds of pictures that Windows would print with a window of its own.
const PRINTED: [&str; 12] = ["image", ".png", ".jpg", ".jpeg", ".jfif", ".webp", ".bmp", ".gif", ".tif", ".tiff", ".heic", ".avif"];

/// The sheet of paper that Windows shows for text.
const TEXT_ICON: &str = r"C:\Windows\System32\imageres.dll,-102";

#[derive(Clone, PartialEq, Debug)]
struct Value {
    key: String,
    name: String,
    text: String,
}

fn value(key: String, name: &str, text: impl Into<String>) -> Value {
    Value { key, name: name.into(), text: text.into() }
}

/// A command that Windows runs itself. Without the empty value it hands the job to someone else after all.
fn command(key: String, line: String) -> [Value; 2] {
    let key = format!("{key}\\command");
    [value(key.clone(), "", line), value(key, "DelegateExecute", "")]
}

/// Everything that should be in the registry, as far as the programs for it are in `folder`.
fn wanted(folder: &Path, text_types: &[String]) -> Vec<Value> {
    let program = |name: &str| Some(folder.join(name)).filter(|path| path.exists()).map(|path| path.to_string_lossy().into_owned());
    let mut all = Vec::new();
    if let Some(files) = program("kfiles.exe") {
        for class in FOLDERS {
            for verb in ["kfiles", "open", "explore"] {
                all.extend(command(format!(r"{class}\shell\{verb}"), format!("\"{files}\" \"%1\"")));
            }
            all.push(value(format!(r"{class}\shell"), "", "kfiles"));
            all.push(value(format!(r"{class}\shell\kfiles"), "", "Open in Files"));
        }
        for verb in ["open", "explore"] {
            all.extend(command(format!(r"{BIN}\shell\{verb}"), format!("\"{files}\" shell:RecycleBinFolder")));
        }
        all.extend(command(format!(r"{HOME}\shell\opennewwindow"), format!("\"{files}\"")));
        all.push(value(format!(r"CLSID\{OURS}\LocalServer32"), "", format!("\"{files}\" --host")));
        all.extend(FOLDER_WINDOWS.map(|class| value(format!(r"CLSID\{class}\TreatAs"), "", OURS)));
    }
    for (library, node) in [("kpick.dll", ""), ("kpick32.dll", r"Wow6432Node\")] {
        for (dialog, library) in DIALOGS.iter().filter_map(|dialog| Some((dialog, program(library)?))) {
            let key = format!(r"{node}CLSID\{dialog}\InprocServer32");
            all.push(value(key.clone(), "", library));
            all.push(value(key, "ThreadingModel", "Apartment"));
        }
    }
    if let Some(settings) = program("ksettings.exe") {
        for (verb, page) in [("Display", "display"), ("Personalize", "look")] {
            all.extend(command(format!(r"DesktopBackground\Shell\{verb}"), format!("\"{settings}\" {page}")));
        }
    }
    let print = program("kprint.exe");
    if let Some(print) = &print {
        for kind in PRINTED.iter().map(|kind| format!(r"SystemFileAssociations\{kind}\shell\print")) {
            // Windows' own window for photos comes first unless its name is empty.
            all.push(value(format!(r"{kind}\DropTarget"), "CLSID", ""));
            all.extend(command(kind, format!("\"{print}\" \"%1\"")));
        }
    }
    if let Some(note) = program("knote.exe") {
        for class in text_types {
            for verb in ["open", "Edit"] {
                all.extend(command(format!(r"{class}\Shell\{verb}"), format!("\"{note}\" \"%1\"")));
            }
            if let Some(print) = &print {
                all.extend(command(format!(r"{class}\Shell\Print"), format!("\"{print}\" \"%1\"")));
            }
            all.push(value(format!(r"{class}\DefaultIcon"), "", TEXT_ICON));
        }
        // Under "Open with", for every kind of file.
        let own = r"Applications\knote.exe";
        all.push(value(own.into(), "FriendlyAppName", "Notepad"));
        all.extend(command(format!(r"{own}\shell\open"), format!("\"{note}\" \"%1\"")));
    }
    let links = [(apps::SNIPPING, "Snipping Tool", SNIP_LINKS, " \"%1\""), ("kcalc.exe", "Calculator", CALCULATOR_LINKS, "")];
    for (path, name, links, words) in links.into_iter().filter_map(|(file, name, links, words)| Some((program(file)?, name, links, words))) {
        for link in links {
            all.push(value(link.into(), "", format!("URL:{name}")));
            all.push(value(link.into(), "URL Protocol", ""));
            all.extend(command(format!(r"{link}\shell\open"), format!("\"{path}\"{words}")));
        }
    }
    if let Some(paint) = program("kpaint.exe") {
        all.extend(pictures(&paint));
    }
    all
}

/// Pictures are edited in Paint. What opens them stays the user's choice, except for the kinds with layers,
/// which nothing else in Windows knows.
fn pictures(paint: &str) -> Vec<Value> {
    const KINDS: [&str; 16] = [".png", ".jpg", ".jpeg", ".jfif", ".webp", ".bmp", ".gif", ".tif", ".tiff", ".ico", ".tga", ".qoi", ".heic", ".avif", ".psd", ".dds"];
    const LAYERED: [&str; 2] = [".ora", ".pdn"];
    const CLASS: &str = "ksuite.picture";
    let own = r"Applications\kpaint.exe";
    let open = |key: String| command(key, format!("\"{paint}\" \"%1\""));
    let mut all = vec![value(own.into(), "FriendlyAppName", "Paint"), value(CLASS.into(), "", "Picture with layers"), value(format!(r"{CLASS}\DefaultIcon"), "", format!("{paint},0"))];
    // Windows does not count all of these as pictures, so each kind is named.
    let edited = KINDS.iter().chain(&["image"]).map(|kind| format!(r"SystemFileAssociations\{kind}\shell\edit"));
    all.extend(edited.chain([format!(r"{own}\shell\open"), format!(r"{CLASS}\shell\open")]).flat_map(open));
    all.extend(KINDS.iter().chain(&LAYERED).map(|kind| value(format!(r"{own}\SupportedTypes"), kind, "")));
    all.extend(LAYERED.map(|kind| value(kind.into(), "", CLASS)));
    all
}

/// Where all this is written, and where the suite is.
struct Place {
    classes: String,
    folder: PathBuf,
}

impl Place {
    fn usual() -> Self {
        Self { classes: CLASSES.into(), folder: apps::file("") }
    }

    /// The kinds of file that open in Windows' Notepad. It is a packaged app, and those get a class of
    /// their own for each group of file types, with a name that nobody can guess. When the app is removed
    /// they go with it, though the files still ask for them, so the ones in the record are kept alive.
    fn text_types(&self, known: &[(String, String, Option<String>)]) -> Vec<String> {
        let belongs = |class: &String| {
            let app = |verb| registry::text(USER, &format!(r"{}\{class}\Shell\{verb}", self.classes), "AppUserModelID");
            class.starts_with("AppX") && [app("open"), app("Edit")].iter().flatten().any(|app| app == apps::NOTEPAD)
        };
        let class = |key: &str| Some(key.strip_prefix(&self.classes)?.trim_start_matches('\\').split('\\').next()?.to_string());
        let mut all: Vec<String> = registry::subkeys(USER, &self.classes).into_iter().filter(belongs).collect();
        all.extend(known.iter().filter_map(|(key, ..)| class(key)).filter(|class| class.starts_with("AppX")));
        all.sort();
        all.dedup();
        all
    }

    fn record(&self) -> PathBuf {
        self.folder.join("claims.txt")
    }

    /// Points Windows to the suite. An update of one of Windows' programs may undo a part of that, so the bar
    /// asks for this again whenever it starts; `new` is for the first time.
    fn make(&self, new: bool) {
        let Ok(old) = std::fs::read_to_string(self.record()).or_else(|error| if new { Ok(String::new()) } else { Err(error) }) else { return };
        let (mut before, mut changed) = (read(&old), false);
        for Value { key, name, text } in wanted(&self.folder, &self.text_types(&before)) {
            let key = format!("{}\\{key}", self.classes);
            let now = registry::string(USER, &key, &name);
            if now.as_ref() == Some(&text) {
                continue;
            }
            before.retain(|(k, n, _)| (k, n) != (&key, &name));
            before.push((key.clone(), name.clone(), now));
            registry::set_text(&key, &name, &text);
            changed = true;
        }
        if changed || new {
            let line = |(key, name, old): &(String, String, Option<String>)| match old {
                Some(old) => format!("{key}\t{name}\t{old}\n"),
                None => format!("{key}\t{name}\n"),
            };
            let _ = std::fs::write(self.record(), before.iter().map(line).collect::<String>());
            tell_windows();
        }
    }

    /// Gives everything back that is still the way `make` left it.
    fn withdraw(&self) {
        let before = read(&std::fs::read_to_string(self.record()).unwrap_or_default());
        for Value { key, name, text } in wanted(&self.folder, &self.text_types(&before)) {
            let key = format!("{}\\{key}", self.classes);
            if registry::string(USER, &key, &name) != Some(text) {
                continue;
            }
            match before.iter().find(|(k, n, _)| (k, n) == (&key, &name)) {
                Some((_, _, Some(old))) => registry::set_text(&key, &name, old),
                _ => registry::forget(&key, &name),
            }
        }
        let _ = std::fs::remove_file(self.record());
        tell_windows();
    }
}

/// `--desktop on`: the suite's own desktop, now and after every sign-in.
pub fn take_shell() {
    let Ok(program) = std::env::current_exe() else { return };
    registry::set_text(SIGN_IN, SHELL, &format!("\"{}\" --shell", program.display()));
    show_tray();
    if !crate::host::is_on() {
        crate::autostart::settle();
        if let Some(files) = kit::sibling("kfiles.exe") {
            let _ = std::process::Command::new(files).arg("--learn-desktop").status();
        }
    }
    crate::spawn(&["--shell"]);
    link(true);
}

/// Whether programs that open a page of Windows' own Settings, which need Explorer, get the suite's.
pub fn link(on: bool) {
    if let Some(setup) = kit::sibling("ksetup.exe") {
        let _ = std::process::Command::new(setup).args(["--links", if on { "on" } else { "off" }]).status();
    }
}

/// Whether the user wants the suite's desktop instead of Explorer's.
pub fn has_shell() -> bool {
    registry::string(USER, SIGN_IN, SHELL).is_some_and(|shell| shell.to_lowercase().contains("kshell.exe"))
}

/// Explorer is what starts at the next sign-in. Leaves alone what somebody else put there.
pub fn leave_shell() {
    if has_shell() {
        registry::forget(SIGN_IN, SHELL);
    }
}

/// Settings from before there were icons of programs in the bar get a place for them.
fn show_tray() {
    let settings = kit::settings::Settings::load();
    if ["left", "center", "right"].iter().all(|side| !settings.words(side).contains(&"tray".into())) {
        kit::settings::change("right", &format!("tray {}", settings.text("right")));
    }
}

pub fn make(new: bool) {
    Place::usual().make(new);
}

pub fn withdraw() {
    Place::usual().withdraw();
}

/// A line is a key, a name and the old text, which is missing if there was no such value.
fn read(text: &str) -> Vec<(String, String, Option<String>)> {
    let line = |line: &str| {
        let mut parts = line.split('\t').map(String::from);
        Some((parts.next()?, parts.next()?, parts.next()))
    };
    text.lines().filter_map(line).collect()
}

fn tell_windows() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_given_back() {
        let folder = std::env::temp_dir().join(format!("claims {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        ["kfiles.exe", "knote.exe", "kpick.dll", "kpick32.dll", "ksettings.exe"].iter().for_each(|name| std::fs::write(folder.join(name), "").unwrap());
        let root = r"Software\ksuite test".to_string();
        let place = Place { classes: format!(r"{root}\Classes"), folder: folder.clone() };
        let key = |key: &str| format!(r"{}\{key}", place.classes);
        let read = |at: &str, name: &str| registry::string(USER, &key(at), name);
        let theirs = r"AppXtext\Shell\open";
        registry::set_text(&key(theirs), "AppUserModelID", apps::NOTEPAD);
        registry::set_text(&key(&format!(r"{theirs}\command")), "", "Notepad.exe");
        registry::set_text(&key(&format!(r"{theirs}\command")), "DelegateExecute", "{1}");
        registry::set_text(&key(r"AppXother\Shell\open"), "AppUserModelID", "Paint");
        registry::set_text(&key(r"Drive\shell\theirs"), "", "Scan");

        place.make(false);
        assert_eq!(read(r"Drive\shell", ""), None, "only an installation starts this");
        place.make(true);
        let note = folder.join("knote.exe");
        assert_eq!(read(r"AppXtext\Shell\open\command", ""), Some(format!("\"{}\" \"%1\"", note.display())));
        assert_eq!(read(r"AppXtext\Shell\open\command", "DelegateExecute"), Some(String::new()));
        assert_eq!(read(r"AppXother\Shell\open\command", ""), None);
        assert_eq!(read(r"Drive\shell", "").as_deref(), Some("kfiles"));
        assert!(read(&format!(r"Wow6432Node\CLSID\{}\InprocServer32", DIALOGS[0]), "").unwrap().ends_with("kpick32.dll"));

        // An update of Notepad puts its own command back, in a new version.
        registry::set_text(&key(&format!(r"{theirs}\command")), "", "Notepad 2.exe");
        place.make(false);
        assert!(read(r"AppXtext\Shell\open\command", "").unwrap().contains("knote.exe"));

        // Removing Notepad takes its classes along, and the files must not go to some other program then.
        let _ = unsafe { windows::Win32::System::Registry::RegDeleteTreeW(USER, &windows::core::HSTRING::from(key("AppXtext"))) };
        place.make(false);
        assert!(read(r"AppXtext\Shell\open\command", "").unwrap().contains("knote.exe"));
        // It writes them anew when it is installed again.
        registry::set_text(&key(theirs), "AppUserModelID", apps::NOTEPAD);
        registry::set_text(&key(&format!(r"{theirs}\command")), "", "Notepad 3.exe");
        registry::set_text(&key(&format!(r"{theirs}\command")), "DelegateExecute", "{1}");

        place.withdraw();
        assert_eq!(read(r"AppXtext\Shell\open\command", "").as_deref(), Some("Notepad 3.exe"));
        assert_eq!(read(r"AppXtext\Shell\open\command", "DelegateExecute").as_deref(), Some("{1}"));
        let mut left = registry::subkeys(USER, &place.classes);
        left.sort();
        assert_eq!(left, ["AppXother", "AppXtext", "Drive"]);
        assert_eq!(registry::subkeys(USER, &key(r"Drive\shell")), ["theirs"]);
        let _ = unsafe { windows::Win32::System::Registry::RegDeleteTreeW(USER, &windows::core::HSTRING::from(root)) };
        std::fs::remove_dir_all(folder).unwrap();
    }
}
