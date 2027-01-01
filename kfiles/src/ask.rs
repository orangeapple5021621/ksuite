//! What another program asks of this window: where to save something, or what to open.
//! It arrives as lines of `word<TAB>value`; the answer goes back the same way.

use crate::folder::Entry;
use crate::shell::known_folder;
use kit::Input;
use std::fs::File;
use std::io::Write;
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT, HWND, WAIT_TIMEOUT};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_OUTPUT_HANDLE};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::FOLDERID_Downloads;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The window only shows once it is clear where it starts, and until then it looks as if nothing happened.
const PATIENCE: Duration = Duration::from_secs(2);
const CANCELLED: &str = "cancelled\n";
static LINE: Mutex<Option<File>> = Mutex::new(None);

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mode {
    Save,
    #[default]
    Open,
    Many,
    Folder,
}

pub struct Type {
    pub label: String,
    /// In lower case; empty for a type that takes everything.
    pub endings: Vec<String>,
}

#[derive(Default)]
pub struct Ask {
    pub mode: Mode,
    pub title: String,
    pub types: Vec<Type>,
    pub kind: usize,
    pub name: Input,
    /// The file that would be replaced; the user is asked about it once.
    pub replaces: Option<PathBuf>,
    owner: isize,
    /// Who waits for the answer.
    process: u32,
    program: String,
    folder: PathBuf,
    usual: PathBuf,
    button: String,
    /// What a name without an ending gets, if the program wants that.
    ending: Option<String>,
    pub overwrite: bool,
    /// It comes from a program of the suite, which has no window of Windows to go back to.
    pub ours: bool,
}

impl Ask {
    pub fn parse(text: &str) -> Self {
        let mut ask = Self::default();
        let mut name = String::new();
        for (word, value) in text.lines().filter_map(|line| line.split_once('\t')) {
            match word {
                "mode" => {
                    ask.mode = match value {
                        "save" => Mode::Save,
                        "many" => Mode::Many,
                        "folder" => Mode::Folder,
                        _ => Mode::Open,
                    }
                }
                "owner" => ask.owner = value.parse().unwrap_or(0),
                "process" => ask.process = value.parse().unwrap_or(0),
                "program" => ask.program = value.to_lowercase(),
                "title" => ask.title = value.into(),
                "button" => ask.button = value.replace('&', ""),
                "folder" => ask.folder = value.into(),
                "usual" => ask.usual = value.into(),
                "name" => name = value.into(),
                "ending" => ask.ending = Some(value.trim_start_matches('.').into()),
                "kind" => ask.kind = value.parse().unwrap_or(0),
                "overwrite" => ask.overwrite = true,
                "ours" => ask.ours = true,
                "type" => {
                    let (label, patterns) = value.split_once('\t').unwrap_or((value, "*"));
                    ask.types.push(Type::new(label, patterns));
                }
                _ => {}
            }
        }
        // Some programs hand over the whole path as the name.
        let whole = PathBuf::from(&name);
        if let (true, Some(folder), Some(file)) = (whole.is_absolute(), whole.parent(), whole.file_name()) {
            ask.folder = folder.into();
            name = file.to_string_lossy().into_owned();
        }
        ask.kind = ask.kind.min(ask.types.len().saturating_sub(1));
        ask.call(&name);
        ask
    }

    /// Suggests a name, with everything before its ending selected.
    pub fn call(&mut self, name: &str) {
        let stem = name.rfind('.').filter(|at| *at > 0).unwrap_or(name.len());
        self.name = Input::new(name, stem);
    }

    /// Where the program wants to start, or else where it was last time.
    pub fn start(&self) -> PathBuf {
        let is_kept = |folder: &PathBuf| !folder.starts_with(std::env::temp_dir());
        let last = memory().into_iter().find(|(program, _)| *program == self.program).map(|(_, folder)| folder).filter(is_kept);
        let folders = [Some(self.folder.clone()), last, Some(self.usual.clone()), known_folder(&FOLDERID_Downloads)];
        let folders: Vec<PathBuf> = folders.into_iter().flatten().collect();
        let mut there = kit::in_time(PATIENCE, folders.clone(), |folder| folder.is_dir()).zip(folders);
        there.find_map(|(is_there, folder)| is_there?.then_some(folder)).unwrap_or_else(|| "C:\\".into())
    }

    /// What the folder is for, if the program says so.
    pub fn question(&self) -> Option<&str> {
        (self.mode == Mode::Folder && !["", "Open"].contains(&self.title.as_str())).then_some(&self.title)
    }

    pub fn fits(&self, entry: &Entry) -> bool {
        let all = || self.types.get(self.kind).is_none_or(|t| t.endings.is_empty() || t.takes(&entry.name) || entry.ending() == "lnk");
        entry.folder || self.mode != Mode::Folder && all()
    }

    /// The type that leaves nothing out, unless it is the chosen one.
    pub fn type_for_all(&self) -> Option<usize> {
        self.types.iter().position(|t| t.endings.is_empty()).filter(|_| self.types.get(self.kind).is_some_and(|t| !t.endings.is_empty()))
    }

    /// Another type also changes the ending of the suggested name.
    pub fn choose_type(&mut self, kind: usize) {
        self.kind = kind;
        let Some(ending) = self.types.get(kind).and_then(|t| t.endings.first()).cloned() else { return };
        let name = self.name.text().to_string();
        let known = |e: &str| self.types.iter().any(|t| t.endings.iter().any(|x| x.eq_ignore_ascii_case(e)));
        if let Some((stem, _)) = name.rsplit_once('.').filter(|(stem, old)| !stem.is_empty() && known(old)) {
            self.call(&format!("{stem}.{ending}"));
        }
    }

    /// The path with the ending the chosen type calls for.
    pub fn finish(&self, path: &Path) -> PathBuf {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.trim_end_matches(['.', ' ']);
        let kind = self.types.get(self.kind);
        // Whoever writes the ending too, over the part of the name that is selected, has it twice.
        let twice = |e: &String| name.to_lowercase().ends_with(&format!(".{e}.{e}").to_lowercase());
        let double = kind.and_then(|t| t.endings.iter().find(|e| twice(e))).map_or(0, |e| e.len() + 1);
        let name = name.get(..name.len() - double).unwrap_or(name);
        if let Some(name) = self.written_kind(name).filter(|_| self.ours) {
            return path.with_file_name(name);
        }
        let Some(usual) = &self.ending else { return path.with_file_name(name) };
        let missing = match kind.filter(|t| !t.endings.is_empty()) {
            Some(kind) if kind.takes(name) => None,
            Some(kind) => Some(kind.endings.iter().find(|e| e.eq_ignore_ascii_case(usual)).unwrap_or(&kind.endings[0])),
            None => Some(usual).filter(|usual| !usual.is_empty() && !name.contains('.')),
        };
        path.with_file_name(missing.map_or(name.to_string(), |ending| format!("{name}.{ending}")))
    }

    /// The suite's own programs go by the ending. One that is written by hand counts more than the chosen
    /// type, also if the suggested one is still behind it.
    fn written_kind<'a>(&self, name: &'a str) -> Option<&'a str> {
        let known = |name: &str| self.types.iter().any(|t| t.takes(name));
        let stem = name.rsplit_once('.').map(|(stem, _)| stem).filter(|stem| known(stem));
        known(name).then_some(stem.unwrap_or(name))
    }

    pub fn button(&self) -> &str {
        match self.mode {
            _ if self.replaces.is_some() => "Replace",
            _ if !self.button.is_empty() => &self.button,
            Mode::Save => "Save",
            Mode::Folder => "Choose",
            _ => "Open",
        }
    }

    /// Where a window of this size sits in the middle of the one that asks, in real pixels.
    pub fn place(&self, w: i32, h: i32) -> Option<[i32; 4]> {
        let (owner, mut area) = (HWND(self.owner as *mut _), Default::default());
        unsafe {
            if self.owner == 0 || !IsWindowVisible(owner).as_bool() || IsIconic(owner).as_bool() {
                return None;
            }
            GetWindowRect(owner, &mut area).ok()?;
            let monitor = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
            let (screen, scale) = (kit::window::monitor_area(monitor, true), kit::scale::of_monitor(monitor));
            let [w, h] = [w, h].map(|long| (long as f32 * scale) as i32);
            let within = |at: i32, low: f32, long: f32, own: i32| at.min((low + long) as i32 - own).max(low as i32);
            let (x, y) = ((area.left + area.right - w) / 2, (area.top + area.bottom - h) / 2);
            Some([within(x, screen.x, screen.w, w), within(y, screen.y, screen.h, h), w, h])
        }
    }

    /// Stays in front of the window that asks, and goes wherever that goes.
    pub fn belong(&self, win: kit::Win) {
        if self.owner != 0 {
            unsafe { SetWindowLongPtrW(win.hwnd, GWLP_HWNDPARENT, self.owner) };
        }
    }

    /// Ends Files once the program or the window that asks is gone.
    pub fn watch(&self) {
        let (owner, process) = (self.owner, self.process);
        std::thread::spawn(move || unsafe {
            let Ok(program) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) else { return };
            let has_owner = || owner == 0 || IsWindow(Some(HWND(owner as *mut _))).as_bool();
            while WaitForSingleObject(program, 500) == WAIT_TIMEOUT && has_owner() {}
            say(CANCELLED);
            std::process::exit(0);
        });
    }

    /// Hands the answer to the program; no paths means the user changed their mind.
    pub fn answer(&self, paths: &[PathBuf]) {
        let lines: String = paths.iter().map(|p| format!("{}\n", p.display())).collect();
        let answer = if paths.is_empty() { CANCELLED.into() } else { format!("picked\n{}\n{lines}", self.kind) };
        if !paths.is_empty() {
            let folder = if self.mode == Mode::Folder { Some(paths[0].as_path()) } else { paths[0].parent() };
            folder.into_iter().for_each(|folder| self.remember(folder));
        }
        // Before this window goes, or Windows would hand the keyboard to some other program.
        if self.owner != 0 {
            unsafe {
                let _ = EnableWindow(HWND(self.owner as *mut _), true);
                let _ = SetForegroundWindow(HWND(self.owner as *mut _));
            }
        }
        // The program goes on at once, and may switch its window off again for a question of its own.
        say(&answer);
    }

    fn remember(&self, folder: &Path) {
        const MOST: usize = 60;
        if !self.program.is_empty() {
            let rest = memory().into_iter().filter(|(program, _)| *program != self.program).take(MOST - 1);
            let all = std::iter::once((self.program.clone(), folder.to_path_buf())).chain(rest);
            let lines: String = all.map(|(program, folder)| format!("{program}\t{}\n", folder.display())).collect();
            let _ = std::fs::write(memory_file(), lines);
        }
    }
}

/// Keeps the line to the program that asked away from everything that is started from here. Otherwise that would hold
/// it open, and the program would wait for the end of the answer until all of it is closed.
pub fn keep_line() {
    unsafe {
        let Some(line) = GetStdHandle(STD_OUTPUT_HANDLE).ok().filter(|line| !line.is_invalid()) else { return };
        let _ = SetHandleInformation(line, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
        let _ = SetStdHandle(STD_OUTPUT_HANDLE, HANDLE::default());
        *LINE.lock().unwrap() = Some(File::from_raw_handle(line.0));
    }
}

/// Only the first answer counts. The program that asked may be gone, and then nobody listens.
fn say(answer: &str) {
    if let Some(mut line) = LINE.lock().unwrap().take() {
        let _ = line.write_all(answer.as_bytes());
    }
}

impl Type {
    /// `patterns` is what programs give Windows, such as `*.png;*.jpg`.
    fn new(label: &str, patterns: &str) -> Self {
        let ending = |p: &str| p.trim().strip_prefix("*.").map(str::to_lowercase);
        let endings: Option<Vec<String>> = patterns.split(';').filter(|p| !p.trim().is_empty()).map(ending).collect();
        let endings = endings.filter(|all| all.iter().all(|e| !e.contains(['*', '?']))).unwrap_or_default();
        Self { label: label.into(), endings }
    }

    fn takes(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.endings.iter().any(|e| name.strip_suffix(e.as_str()).is_some_and(|stem| stem.ends_with('.')))
    }
}

fn memory_file() -> PathBuf {
    kit::settings::folder().join("picked.txt")
}

/// The folder each program last used, newest first.
fn memory() -> Vec<(String, PathBuf)> {
    let text = std::fs::read_to_string(memory_file()).unwrap_or_default();
    text.lines().filter_map(|line| line.split_once('\t')).map(|(program, folder)| (program.into(), folder.into())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(text: &str) -> Ask {
        Ask::parse(text)
    }

    fn named(ask: &Ask, name: &str) -> String {
        ask.finish(&Path::new("C:\\a").join(name)).file_name().unwrap().to_string_lossy().into_owned()
    }

    #[test]
    fn requests_are_understood() {
        let ask = ask("mode\tsave\nname\tC:\\Windows\\note.final.txt\nkind\t7\ntype\tText\t*.txt;*.LOG\ntype\tAll\t*.*\nending\ttxt\nnonsense\n");
        assert_eq!((ask.mode, ask.folder.to_str(), ask.name.text(), ask.kind), (Mode::Save, Some("C:\\Windows"), "note.final.txt", 1));
        assert_eq!((ask.types[0].endings.join(" "), ask.types[1].endings.len()), ("txt log".into(), 0));
        assert_eq!((ask.start().to_str(), ask.button()), (Some("C:\\Windows"), "Save"));
    }

    #[test]
    fn names_get_the_ending_of_their_type() {
        let mut one = ask("mode\tsave\nname\tphoto.png\ntype\tPNG\t*.png\ntype\tJPEG\t*.jpg;*.jpeg\ntype\tAll\t*\nending\tpng");
        assert_eq!((named(&one, "a"), named(&one, "a.PNG"), named(&one, "a.jpg"), named(&one, "v1.2")), ("a.png".into(), "a.PNG".into(), "a.jpg.png".into(), "v1.2.png".into()));
        one.choose_type(1);
        assert_eq!((one.name.text(), named(&one, "b"), named(&one, "b.jpeg")), ("photo.jpg", "b.jpg".into(), "b.jpeg".into()));
        one.choose_type(2);
        assert_eq!((one.name.text(), named(&one, "c"), named(&one, "c.gif. ")), ("photo.jpg", "c.png".into(), "c.gif".into()));
        let own = ask("ours\tyes\nmode\tsave\nname\tphoto.png\ntype\tPNG\t*.png\ntype\tJPEG\t*.jpg;*.jpeg\nending\tpng");
        assert_eq!(["a", "a.jpg", "a.jpg.png", "a.b.png", "a.txt"].map(|name| named(&own, name)), ["a.png", "a.jpg", "a.jpg", "a.b.png", "a.txt.png"]);
        assert_eq!(named(&ask("mode\tsave\ntype\tPNG\t*.png"), "bare"), "bare", "programs that add endings themselves are left to it");
        assert_eq!(named(&ask("mode\tsave\ntype\tPacked\t*.tar.gz\nending\ttar.gz"), "x.tar.gz"), "x.tar.gz");
    }

    #[test]
    fn only_fitting_files_are_offered() {
        let file = |name: &str, folder| Entry { name: name.into(), path: name.into(), folder, size: 0, modified: 0, attributes: 0, within: None };
        let open = ask("mode\topen\ntype\tPictures\t*.png");
        assert!(open.fits(&file("a.PNG", false)) && open.fits(&file("b", true)) && !open.fits(&file("c.txt", false)));
        assert!(ask("mode\topen").fits(&file("c.txt", false)));
        assert!(!ask("mode\tfolder").fits(&file("c.txt", false)));
    }
}
