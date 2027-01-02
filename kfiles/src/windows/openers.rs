//! The programs that can open a file, for "Open with".

use crate::deeds::say;
use crate::native::shell::data_of;
use kit::address::Choice;
use kit::popup::{Item, More};
use kit::registry::{self, CLASSES, USER};
use kit::{Sprite, Win};
use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// The numbers of the menu's entries.
const FIRST: u32 = 60;
const MOST: usize = 16;
const OTHER: u32 = FIRST + MOST as u32;
const PICTURE: i32 = 16;
/// Where programs and endings of this user are written down for everybody to read.
const OWN: &str = r"Software\Classes";

thread_local!(static FOUND: RefCell<Vec<IAssocHandler>> = const { RefCell::new(Vec::new()) });

/// Turns Windows' entry that asks for a program into a menu of those that fit, and our question for any other.
pub fn dress(asks: &mut Item, files: &[PathBuf]) {
    let [file] = files else { return };
    let Some(kind) = file.extension().map(|kind| format!(".{}", kind.to_string_lossy())) else { return };
    asks.name = "Open with".into();
    asks.more = More::Later(Box::new(move || {
        let found = fitting(&kind);
        let programs = found.iter().zip(FIRST..).map(|(program, id)| Item { picture: picture(program, PICTURE), ..Item::new(id, called(program)) });
        let items = programs.chain((!found.is_empty()).then(Item::line)).chain([Item::new(OTHER, "Something else\u{2026}").glyph("\u{E712}")]).collect();
        FOUND.set(found);
        items
    }));
}

/// Opens the files with the program behind this entry. Returns false if it is none of these.
pub fn picked(win: Win, id: u32, files: &[PathBuf]) -> bool {
    if let (OTHER, [file]) = (id, files) {
        let _ = std::env::current_exe().and_then(|own| Command::new(own).arg("--with").arg(file).spawn());
        return true;
    }
    let program = FOUND.with_borrow(|found| id.checked_sub(FIRST).and_then(|at| found.get(at as usize)).cloned());
    let Some(program) = program else { return false };
    open(win, &program, files);
    true
}

fn open(win: Win, program: &IAssocHandler, files: &[PathBuf]) {
    // Windows starts packaged apps through Explorer here, too.
    let app = Some(unsafe { taken(program.GetName()) }).filter(|name| name.contains('!') && kit::sight::is_desktop_ours());
    if let Some((app, file)) = app.zip(files.first()) {
        kit::app::open_with(&app, file);
    } else if let Ok(files) = data_of(win, files) {
        let _ = unsafe { program.Invoke(&files) };
    }
}

/// A program to open a file with.
#[derive(Clone)]
pub enum Program {
    Known(IAssocHandler),
    /// Somebody picked its file, and nobody else knows it.
    File(PathBuf),
}

impl Program {
    pub fn called(&self) -> String {
        match self {
            Self::Known(program) => called(program),
            Self::File(file) => {
                let name = || file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                kit::program::description(&file.to_string_lossy()).filter(|name| !name.trim().is_empty()).unwrap_or_else(name)
            }
        }
    }

    pub fn picture(&self, size: i32) -> Option<Sprite> {
        match self {
            Self::Known(program) => picture(program, size),
            Self::File(file) => kit::icon::of_program(&file.to_string_lossy(), size),
        }
    }

    pub fn open(&self, win: Win, file: &Path) -> bool {
        match self {
            Self::Known(program) => {
                open(win, program, &[file.into()]);
                true
            }
            Self::File(program) => start(program, &file.to_string_lossy()),
        }
    }

    /// How the suite remembers it for addresses of a kind.
    pub fn choice(&self, kind: &str) -> Option<Choice> {
        match self {
            Self::Known(_) => self.class().filter(|class| *class != kind).map(Choice::Class),
            Self::File(file) => Some(Choice::File(file.display().to_string())),
        }
    }

    /// The name under which Windows keeps how this program opens files.
    fn class(&self) -> Option<String> {
        match self {
            Self::Known(program) => {
                let named: IObjectWithProgID = program.cast().ok()?;
                let class = Some(unsafe { taken(named.GetProgID()) }).filter(|class| !class.is_empty());
                // It has none if Windows knows the program only by its file.
                class.or_else(|| Self::File(unsafe { taken(program.GetName()) }.into()).class())
            }
            Self::File(file) => {
                let class = format!(r"Applications\{}", file.file_name().filter(|_| file.is_absolute())?.to_string_lossy());
                let command = format!(r"{class}\shell\open\command");
                if registry::text(CLASSES, &command, "").is_none() {
                    registry::set_text(&format!(r"{OWN}\{command}"), "", &format!("\"{}\" \"%1\"", file.display()));
                }
                Some(class)
            }
        }
    }

    /// Has files of this kind opened by this program from now on. Only for those that nobody has chosen a
    /// program for so far, as Windows guards such a choice. Returns whether it holds.
    pub fn always(&self, kind: &str) -> bool {
        let Some(class) = self.class().filter(|_| !kit::app::is_chosen(kind)) else { return false };
        let key = format!(r"{OWN}\{kind}");
        let before = registry::string(USER, &key, "");
        registry::set_text(&key, "", &class);
        tell_windows();
        let holds = asked(ASSOCSTR_PROGID, kind).is_some_and(|now| now.eq_ignore_ascii_case(&class));
        if !holds {
            match before {
                Some(before) => registry::set_text(&key, "", &before),
                None => registry::forget(&key, ""),
            }
            tell_windows();
        }
        holds
    }
}

/// What decides which programs open a file.
pub fn kind_of(file: &Path) -> String {
    file.extension().map(|kind| format!(".{}", kind.to_string_lossy().to_lowercase())).unwrap_or_default()
}

/// Whether a kind is one of files and not of addresses.
pub fn is_of_files(kind: &str) -> bool {
    kind.starts_with('.')
}

/// What all files of a kind are called.
pub fn those(kind: &str) -> String {
    format!("{kind} files")
}

/// Whether a program can be set for all files of a kind.
pub fn can_keep(kind: &str) -> bool {
    !kit::app::is_chosen(kind)
}

/// For some kinds Windows only takes the word of its own Settings, and does not say so before.
pub fn regret(kind: &str, is_one: bool) {
    if is_one {
        return say("Only this once", &format!("Windows keeps to something else for {kind} files."));
    }
    let title = "Windows guards this kind";
    match kit::sibling("kshell.exe").filter(|_| kit::pages::has_windows_settings()) {
        Some(bar) => {
            say(title, &format!("Its own page opens now. Type {kind} there to change what opens these files."));
            let _ = std::process::Command::new(bar).args(["--open", "windows:defaultapps", "open"]).spawn();
        }
        None => say(title, &format!("To change what opens {kind} files, bring Windows' own Settings back in Settings under Look, choose there and remove them again. Your choice stays.")),
    }
}

/// Asks for the file of a program.
pub fn look(win: Win) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Programs"), pszSpec: w!("*.exe") }]).ok()?;
        let start: IShellItem = SHGetKnownFolderItem(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        dialog.SetDefaultFolder(&start).ok()?;
        dialog.Show(Some(win.hwnd)).ok()?;
        let path = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        text.ok().map(PathBuf::from)
    }
}

/// Starts a program with a file or an address as its only word.
pub fn start(program: &Path, with: &str) -> bool {
    let folder = Path::new(with).parent().filter(|folder| folder.is_dir()).or(program.parent()).unwrap_or(program);
    Command::new(program).raw_arg(format!("\"{with}\"")).current_dir(folder).spawn().is_ok()
}

/// Opens an address with the program behind a class, or with what Windows has for it.
pub fn hand_over(address: &str, class: Option<&str>) -> bool {
    let (address, name) = (HSTRING::from(address), HSTRING::from(class.unwrap_or_default()));
    let mut start = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | if class.is_some() { SEE_MASK_CLASSNAME } else { 0 },
        lpFile: PCWSTR(address.as_ptr()),
        lpClass: PCWSTR(name.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut start) }.is_ok()
}

fn tell_windows() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// What Windows knows about a kind of file.
fn asked(what: ASSOCSTR, kind: &str) -> Option<String> {
    let (mut units, mut length) = ([0u16; 520], 520);
    let asked = unsafe { AssocQueryStringW(ASSOCF_NONE, what, &HSTRING::from(kind), None, Some(PWSTR(units.as_mut_ptr())), &mut length) };
    asked.is_ok().then(|| String::from_utf16_lossy(&units[..(length as usize).saturating_sub(1).min(520)]))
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
    let (mut able, mut names) = (able(kind), Vec::new());
    keep_new(&mut able, &mut names);
    if !kind.starts_with('.') {
        return Programs { able: able.into_iter().map(Program::Known).collect(), ..Programs::default() };
    }
    let mut rest = listed(kind, ASSOC_FILTER_NONE);
    keep_new(&mut rest, &mut names);
    rest.sort_by_cached_key(|program| called(program).to_lowercase());
    let (unable, others): (Vec<_>, Vec<_>) = rest.into_iter().partition(|program| supports(program, kind).is_some());
    let [able, others, unable] = [able, others, unable].map(|programs| programs.into_iter().map(Program::Known).collect());
    Programs { able, others, unable }
}

/// The one that opens this kind now, those that Windows recommends, and those that say they can.
fn able(kind: &str) -> Vec<IAssocHandler> {
    if !kind.starts_with('.') {
        return for_addresses(kind);
    }
    let (now, mut all) = (asked(ASSOCSTR_EXECUTABLE, kind).unwrap_or_default(), listed(kind, ASSOC_FILTER_NONE));
    let is_now = |program: &IAssocHandler| !now.is_empty() && unsafe { taken(program.GetName()) }.eq_ignore_ascii_case(&now);
    all.retain(|program| is_now(program) || supports(program, kind) == Some(true));
    all.splice(0..0, listed(kind, ASSOC_FILTER_RECOMMENDED));
    all.sort_by_key(|program| !is_now(program));
    all
}

/// Those that can open this kind. Without any, those that take whatever they get.
fn fitting(kind: &str) -> Vec<IAssocHandler> {
    let mut all = able(kind);
    if all.is_empty() {
        all = listed(kind, ASSOC_FILTER_NONE);
        all.retain(|program| supports(program, kind).is_none());
    }
    keep_new(&mut all, &mut Vec::new());
    all.truncate(MOST);
    all
}

/// Some are known under several classes.
fn keep_new(programs: &mut Vec<IAssocHandler>, names: &mut Vec<String>) {
    programs.retain(|program| {
        let name = called(program);
        let is_new = !name.is_empty() && !names.contains(&name) && !is_gone(program);
        names.push(name);
        is_new
    });
}

/// The programs that say they take addresses which begin like this.
fn for_addresses(kind: &str) -> Vec<IAssocHandler> {
    let mut all = unsafe { SHAssocEnumHandlersForProtocolByApplication(&HSTRING::from(kind)) }.map_or(Vec::new(), |list| taken_from(&list));
    all.retain(|program| !is_ours(program));
    all
}

fn taken_from(list: &IEnumAssocHandlers) -> Vec<IAssocHandler> {
    let (mut all, mut next, mut count) = (Vec::new(), [None], 0);
    while unsafe { list.Next(&mut next, Some(&mut count)) }.is_ok() {
        let Some(program) = next[0].take() else { break };
        all.push(program);
    }
    all
}

fn is_ours(program: &IAssocHandler) -> bool {
    unsafe { taken(program.GetName()) }.to_lowercase().ends_with(r"\kfiles.exe")
}

fn listed(kind: &str, which: ASSOC_FILTER) -> Vec<IAssocHandler> {
    let mut all = unsafe { SHAssocEnumHandlers(&HSTRING::from(kind), which) }.map_or(Vec::new(), |list| taken_from(&list));
    // Files that nothing is known for come to us with the question what opens them, which looks as if we could.
    if !crate::archive::opens(Path::new(&format!("a{kind}"))) {
        all.retain(|program| !is_ours(program));
    }
    all
}

/// Whether a program lists this kind among those it opens, if it has such a list.
fn supports(program: &IAssocHandler, kind: &str) -> Option<bool> {
    let name = unsafe { taken(program.GetName()) };
    let key = format!(r"Applications\{}\SupportedTypes", name.rsplit('\\').next()?);
    registry::has(CLASSES, &key).then(|| registry::string(CLASSES, &key, kind).is_some())
}

unsafe fn taken(text: Result<PWSTR>) -> String {
    let Ok(text) = text else { return String::new() };
    let taken = text.to_string().unwrap_or_default();
    CoTaskMemFree(Some(text.0 as *const _));
    taken
}

fn called(program: &IAssocHandler) -> String {
    unsafe { taken(program.GetUIName()) }
}

/// The file with its icon.
fn place(program: &IAssocHandler) -> String {
    let (mut file, mut number) = (PWSTR::null(), 0);
    unsafe { taken(program.GetIconLocation(&mut file, &mut number).and_then(|_| if file.is_null() { Err(Error::empty()) } else { Ok(file) })) }
}

/// Some leave their entry behind when they are removed.
fn is_gone(program: &IAssocHandler) -> bool {
    let place = place(program);
    let place = Path::new(&place);
    place.is_absolute() && std::fs::symlink_metadata(place).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

fn picture(program: &IAssocHandler, size: i32) -> Option<Sprite> {
    let (place, name) = (place(program), unsafe { taken(program.GetName()) });
    let own = |path: &str| kit::icon::of_program(path, size);
    let app = || Some(kit::app::find(&name).icon).filter(|icon| !icon.is_empty());
    // Apps from the Store give a line that only Windows can read, and are known by their name instead. Some are
    // named by a file that only leads to them.
    own(&place).or_else(|| own(&name)).or_else(|| own(&kit::link::ahead(Path::new(&place))?)).or_else(|| kit::icon::load(&app()?, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_opens_with_something() {
        unsafe { windows::Win32::System::Ole::OleInitialize(None).unwrap() };
        let mut asks = Item::new(500, "Open with...");
        dress(&mut asks, &[r"C:\a.txt".into()]);
        let More::Later(find) = std::mem::take(&mut asks.more) else { panic!() };
        let items = find();
        assert!(items.len() > 2 && items.last().unwrap().id == OTHER && items[0].id == FIRST && !items[0].name.is_empty(), "{:?}", items.iter().map(|item| &item.name).collect::<Vec<_>>());
        dress(&mut asks, &[r"C:\a.txt".into(), r"C:\b.txt".into()]);
        assert!(matches!(asks.more, More::None));
    }
}
