//! Answers Windows' own windows for opening and saving files with Files. Most programs get Files at once (see
//! `kpick`). This is for the rest: those that ask in an older way, and those that were open when the suite was
//! installed, as a program keeps the kind of window it has used before until it is started again.

use crate::adopt::{prepare, veil};
use kpick::files::{ask, Answer};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::LVS_SINGLESEL;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The numbers that Windows gives the parts of these windows.
const NAME_TO_OPEN: i32 = 1148;
const NAME_OF_FOLDER: i32 = 1152;
const TYPES_TO_OPEN: i32 = 1136;
/// Among the first parts in all of these windows, though most throw it away again.
const LIST: i32 = 1120;
/// Only in the look of Windows 2000, which programs still get that watch the window while it is open.
const FOLDERS: i32 = 1137;
const LABEL_OF_FOLDERS: i32 = 1091;
/// In "Browse For Folder": what the program asks, a field for the path, and all other numbers that Windows uses there.
/// The field takes a path even where it is hidden. Only the oldest look has none, and stays as it is.
const QUESTION: i32 = 14146;
const PATH: i32 = 14148;
const OF_TREE: std::ops::RangeInclusive<i32> = 14145..=14153;
/// "Save in:" among the texts of Windows.
const SAVE_IN: u32 = 368;
const OK: i32 = 1;
const CANCEL: usize = 2;

/// True for a window of the kind that Windows makes for questions, but not for a page inside another one.
pub fn is_dialog(window: HWND) -> bool {
    class_of(window) == "#32770" && unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32 & WS_CHILD.0 == 0
}

/// Every message box starts out like this, so a thread waits for the parts that only a window for files has.
/// They come well before the window shows.
pub fn made(window: HWND) {
    let window = window.0 as isize;
    std::thread::spawn(move || {
        let (start, window) = (Instant::now(), HWND(window as *mut _));
        let mut is_prepared = false;
        while unsafe { IsWindow(Some(window)) }.as_bool() && start.elapsed().as_secs() < 10 {
            if !is_prepared && part_of(window, LIST).is_some() {
                prepare(window);
                is_prepared = true;
            }
            if inside(window, &["DUIViewWndClassName"]).is_some() || is_of_2000(window) || is_tree(window) {
                veil(window, true);
                if is_veiled(window) {
                    crate::spawn(&["--fill", &(window.0 as isize).to_string()]);
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(if start.elapsed().as_millis() < 1000 { 3 } else { 30 }));
        }
    });
}

fn is_of_2000(window: HWND) -> bool {
    part_of(window, FOLDERS).is_some() && inside(window, &["SHELLDLL_DefView", "SysListView32"]).is_some()
}

/// "Browse For Folder", with its folders as a tree.
fn is_tree(window: HWND) -> bool {
    part_of(window, QUESTION).is_some() && part_of(window, PATH).is_some_and(|field| class_of(field) == "Edit")
}

/// Windows does not let anyone touch the windows of programs that run as administrator.
fn is_veiled(window: HWND) -> bool {
    WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32).contains(WS_EX_LAYERED)
}

/// Shows Files and hands what was chosen to the invisible window, or shows that window after all.
pub fn fill(window: HWND) {
    let start = Instant::now();
    let form = loop {
        match Form::of(window) {
            Some(form) if unsafe { IsWindowVisible(window) }.as_bool() => break form,
            _ if start.elapsed().as_secs() >= 5 || !unsafe { IsWindow(Some(window)) }.as_bool() => return veil(window, false),
            _ => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    if form.has_more() {
        return veil(window, false);
    }
    loop {
        let paths = match ask(window, &form.request()) {
            Answer::Picked(kind, paths) => {
                form.answer(kind, &paths);
                paths
            }
            Answer::Cancelled => return form.press(CANCEL),
            Answer::None => return veil(window, false),
        };
        if !form.is_refused() {
            return;
        }
        // It may want a printer or another PC, which only its own tree shows.
        if is_tree(window) {
            return veil(window, false);
        }
        // It may have gone into the chosen folder instead of taking it.
        if form.mode == "folder" && form.folder().as_ref() == paths.first() {
            form.press(OK as usize);
            if !form.is_refused() {
                return;
            }
        }
    }
}

struct Form {
    window: HWND,
    mode: &'static str,
    name: HWND,
    types: Option<HWND>,
}

impl Form {
    fn of(window: HWND) -> Option<Self> {
        if is_tree(window) {
            return Some(Self { window, mode: "folder", name: part_of(window, PATH)?, types: None });
        }
        let named = || part_of(window, NAME_TO_OPEN).and_then(|name| inside(name, &["ComboBox", "Edit"]));
        if is_of_2000(window) {
            let list = inside(window, &["SHELLDLL_DefView", "SysListView32"])?;
            let mode = match part_of(window, LABEL_OF_FOLDERS).map(text_of) {
                Some(label) if label == text_of_windows(SAVE_IN) => "save",
                _ if unsafe { GetWindowLongPtrW(list, GWL_STYLE) } as u32 & LVS_SINGLESEL == 0 => "many",
                _ => "open",
            };
            return Some(Self { window, mode, name: named().or_else(|| part_of(window, NAME_OF_FOLDER))?, types: part_of(window, TYPES_TO_OPEN) });
        }
        let page = inside(window, &["DUIViewWndClassName", "DirectUIHWND"])?;
        if let Some(name) = named() {
            let mode = if takes_several(page) { "many" } else { "open" };
            return Some(Self { window, mode, name, types: part_of(window, TYPES_TO_OPEN) });
        }
        if let Some(name) = part_of(window, NAME_OF_FOLDER) {
            return Some(Self { window, mode: "folder", name, types: None });
        }
        let lists: Vec<HWND> = extras(page).filter(|part| class_of(*part) == "ComboBox").collect();
        let name = lists.iter().find_map(|list| inside(*list, &["Edit"]))?;
        let types = lists.into_iter().find(|list| inside(*list, &["Edit"]).is_none());
        Some(Self { window, mode: "save", name, types })
    }

    /// True if the program has added something of its own, which Files cannot show.
    fn has_more(&self) -> bool {
        if is_tree(self.window) {
            let own = |part: HWND| OF_TREE.contains(&unsafe { GetDlgCtrlID(part) }) || [OK, CANCEL as i32].contains(&unsafe { GetDlgCtrlID(part) });
            return children(self.window).any(|part| !own(part) && !class_of(part).starts_with("SHBrowseForFolder"));
        }
        // When saving, Windows keeps one hidden button there itself.
        let mut spare = self.mode == "save";
        let mut is_added = |part: HWND| match class_of(part).as_str() {
            _ if part == self.types.unwrap_or_default() || inside(part, &["Edit"]) == Some(self.name) => false,
            "Button" if !unsafe { IsWindowVisible(part) }.as_bool() => !std::mem::take(&mut spare),
            _ => true,
        };
        // A single one can also lie next to the name, where only Windows' own parts have a number.
        let beside = |part: HWND| ["Button", "Static", "ComboBox", "Edit"].contains(&class_of(part).as_str()) && unsafe { GetDlgCtrlID(part) } == 0;
        if is_of_2000(self.window) {
            // There is always a page for a program's own controls, mostly an empty one.
            return children(self.window).any(|part| beside(part) || class_of(part) == "#32770" && children(part).next().is_some());
        }
        children(self.window).any(beside)
            || inside(self.window, &["DUIViewWndClassName", "DirectUIHWND"]).is_none_or(|page| extras(page).any(&mut is_added))
    }

    fn request(&self) -> String {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(self.window, Some(&mut process)) };
        let program = kit::program::path_of(process);
        let program = Path::new(&program).file_name().unwrap_or_default().to_string_lossy();
        let owner = self.window.0 as isize;
        // Above the tree stands what the program wants to know; the field below only repeats what is chosen.
        let (title, name) = match part_of(self.window, QUESTION).map(text_of).filter(|_| is_tree(self.window)) {
            Some(question) if !question.trim().is_empty() => (question.split_whitespace().collect::<Vec<_>>().join(" "), String::new()),
            Some(_) => (text_of(self.window), String::new()),
            None => (text_of(self.window), text_of(self.name)),
        };
        let mut request = format!("mode\t{}\nowner\t{owner}\nprogram\t{program}\ntitle\t{title}\nname\t{name}\n", self.mode);
        if let Some(folder) = self.folder() {
            request += &format!("folder\t{}\n", folder.display());
        }
        if let Some(types) = self.types {
            request += &format!("kind\t{}\n", send(types, CB_GETCURSEL, 0, 0).max(0));
            for i in 0..send(types, CB_GETCOUNT, 0, 0).max(0) as usize {
                let label = item_of(types, i);
                request += &format!("type\t{label}\t{}\n", patterns_in(&label));
            }
        }
        request
    }

    /// Where the window is, unless it only says so by a name such as "Downloads".
    fn folder(&self) -> Option<PathBuf> {
        if is_of_2000(self.window) {
            return None;
        }
        if is_tree(self.window) {
            return preset(self.window);
        }
        let bar = inside(self.window, &["WorkerW", "ReBarWindow32", "Address Band Root", "msctls_progress32", "Breadcrumb Parent", "ToolbarWindow32"])?;
        path_in(&text_of(bar)).filter(|folder| folder.is_dir())
    }

    fn answer(&self, kind: u32, paths: &[PathBuf]) {
        if let Some(types) = self.types.filter(|types| send(*types, CB_GETCURSEL, 0, 0) != kind as isize) {
            send(types, CB_SETCURSEL, kind as usize, 0);
            if let Ok(parent) = unsafe { GetParent(types) } {
                let changed = (CBN_SELCHANGE as usize) << 16 | unsafe { GetDlgCtrlID(types) } as usize;
                send(parent, WM_COMMAND, changed, types.0 as isize);
            }
        }
        let names = HSTRING::from(names(paths));
        send(self.name, WM_SETTEXT, 0, names.as_ptr() as isize);
        self.press(OK as usize);
    }

    fn press(&self, button: usize) {
        let handle = part_of(self.window, button as i32).unwrap_or_default();
        let _ = unsafe { PostMessageW(Some(self.window), WM_COMMAND, WPARAM(button), LPARAM(handle.0 as isize)) };
    }

    /// Waits for the window to go. It stays if the user says no to replacing a file, for example.
    fn is_refused(&self) -> bool {
        const PATIENCE: Duration = Duration::from_millis(700);
        let mut idle = Instant::now();
        while unsafe { IsWindow(Some(self.window)) }.as_bool() {
            // While it asks something, it is switched off itself.
            let waits = unsafe { IsWindowEnabled(self.window) }.as_bool() && answers(self.window);
            if !waits {
                idle = Instant::now();
            } else if idle.elapsed() > PATIENCE {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }
}

/// Several files go in quotes, as if someone had typed them.
fn names(paths: &[PathBuf]) -> String {
    match paths {
        [one] => one.display().to_string(),
        _ => paths.iter().map(|path| format!("\"{}\"", path.display())).collect::<Vec<_>>().join(" "),
    }
}

/// Windows does not tell which files a type stands for, but most programs write it behind the name: `Pictures (*.png;*.jpg)`.
fn patterns_in(label: &str) -> String {
    let inner = label.rsplit_once('(').and_then(|(_, rest)| rest.split_once(')')).map_or("", |(inner, _)| inner);
    let patterns: Vec<&str> = inner.split([';', ',', ' ']).filter(|p| !p.is_empty()).collect();
    if !patterns.is_empty() && patterns.iter().all(|p| p.starts_with("*.")) { patterns.join(";") } else { "*".into() }
}

/// The path in a text such as "Address: C:\Users", whose first word is in the language of Windows.
fn path_in(text: &str) -> Option<PathBuf> {
    let at = text.find(":\\")?.checked_sub(1)?;
    text.is_char_boundary(at).then(|| text[at..].into())
}

/// The folder that a program has chosen beforehand in the tree. Windows goes there only after the window is up.
fn preset(window: HWND) -> Option<PathBuf> {
    const PATIENCE: Duration = Duration::from_millis(500);
    let start = Instant::now();
    loop {
        match branch(window).ok().and_then(|names| path_along(&names)).filter(|folder| folder.is_dir()) {
            None if start.elapsed() < PATIENCE => std::thread::sleep(Duration::from_millis(40)),
            found => return found,
        }
    }
}

/// The names from the chosen folder of a tree up to its root.
fn branch(window: HWND) -> Result<Vec<String>> {
    unsafe {
        let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let is_chosen = automation.CreatePropertyCondition(UIA_SelectionItemIsSelectedPropertyId, &VARIANT::from(true))?;
        let walker = automation.ControlViewWalker()?;
        let mut item = automation.ElementFromHandle(window)?.FindFirst(TreeScope_Descendants, &is_chosen)?;
        let mut names = Vec::new();
        while item.CurrentControlType()? == UIA_TreeItemControlTypeId {
            names.push(item.CurrentName()?.to_string());
            item = walker.GetParentElement(&item)?;
        }
        Ok(names)
    }
}

/// `["Media", "Windows", "System (C:)", "This PC"]` is `C:\Windows\Media`.
fn path_along(names: &[String]) -> Option<PathBuf> {
    let drive_in = |name: &String| name.split('(').find_map(|part| part.split_once(":)")).map(|(letter, _)| letter.to_string()).filter(|letter| letter.len() == 1);
    let (at, drive) = names.iter().enumerate().find_map(|(at, name)| Some((at, drive_in(name)?)))?;
    let mut path = PathBuf::from(format!("{drive}:\\"));
    path.extend(names[..at].iter().rev());
    Some(path)
}

fn takes_several(page: HWND) -> bool {
    let read = || unsafe {
        let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let list = automation.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from("UIItemsView"))?;
        let view = automation.ElementFromHandle(page)?.FindFirst(TreeScope_Descendants, &list)?;
        view.GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId)?.CurrentCanSelectMultiple()
    };
    read().is_ok_and(|several| several.as_bool())
}

/// What floats on the page of the window: the name and the types when saving, and whatever a program adds.
fn extras(page: HWND) -> impl Iterator<Item = HWND> {
    children(page).filter(|part| class_of(*part) == "FloatNotifySink").flat_map(children)
}

fn children(window: HWND) -> impl Iterator<Item = HWND> {
    let first = unsafe { GetWindow(window, GW_CHILD) }.ok();
    std::iter::successors(first, |part| unsafe { GetWindow(*part, GW_HWNDNEXT) }.ok())
}

/// The part that is reached by going down through these kinds of parts.
fn inside(window: HWND, classes: &[&str]) -> Option<HWND> {
    classes.iter().try_fold(window, |window, class| children(window).find(|part| class_of(*part) == *class))
}

fn part_of(window: HWND, number: i32) -> Option<HWND> {
    unsafe { GetDlgItem(Some(window), number) }.ok()
}

/// A text of the library that makes these windows, in the language of Windows.
fn text_of_windows(number: u32) -> String {
    let mut text = [0u16; 128];
    let length = unsafe {
        let Ok(library) = LoadLibraryExW(w!("comdlg32.dll"), None, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE) else { return String::new() };
        LoadStringW(Some(library.into()), number, PWSTR(text.as_mut_ptr()), text.len() as i32)
    };
    String::from_utf16_lossy(&text[..length.max(0) as usize])
}

fn class_of(window: HWND) -> String {
    let mut class = [0u16; 64];
    let length = unsafe { GetClassNameW(window, &mut class) } as usize;
    String::from_utf16_lossy(&class[..length])
}

/// Does not wait for a program that has stopped answering.
fn send(window: HWND, message: u32, w: usize, l: isize) -> isize {
    let mut answer = 0;
    unsafe { SendMessageTimeoutW(window, message, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG, 5000, Some(&mut answer)) };
    answer as isize
}

fn answers(window: HWND) -> bool {
    unsafe { SendMessageTimeoutW(window, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 100, None) }.0 != 0
}

fn text_of(window: HWND) -> String {
    let mut text = vec![0u16; send(window, WM_GETTEXTLENGTH, 0, 0).max(0) as usize + 1];
    let length = send(window, WM_GETTEXT, text.len(), text.as_mut_ptr() as isize).max(0) as usize;
    String::from_utf16_lossy(&text[..length.min(text.len())])
}

fn item_of(list: HWND, i: usize) -> String {
    let mut text = vec![0u16; send(list, CB_GETLBTEXTLEN, i, 0).max(0) as usize + 1];
    let length = send(list, CB_GETLBTEXT, i, text.as_mut_ptr() as isize).max(0) as usize;
    String::from_utf16_lossy(&text[..length.min(text.len())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_of_windows_are_understood() {
        assert_eq!(patterns_in("Pictures (*.png;*.jpg)"), "*.png;*.jpg");
        assert_eq!(patterns_in("Pictures (new) (*.png, *.jpg)"), "*.png;*.jpg");
        assert_eq!((patterns_in("Text files"), patterns_in("All (*.*)"), patterns_in("Note (old)")), ("*".into(), "*.*".into(), "*".into()));
        assert_eq!(path_in(r"Adresse: C:\Users\a: b"), Some(r"C:\Users\a: b".into()));
        assert_eq!((path_in("Address: Downloads"), path_in(":\\")), (None, None));
        assert_eq!(names(&["C:\\a b.txt".into()]), "C:\\a b.txt");
        assert!(!text_of_windows(SAVE_IN).is_empty());
        let along = |names: &[&str]| path_along(&names.iter().map(|name| name.to_string()).collect::<Vec<_>>());
        assert_eq!(along(&["Media", "Windows", "System (C:)", "This PC"]), Some(r"C:\Windows\Media".into()));
        assert_eq!((along(&["(D:) Films"]), along(&["Documents", "Desktop"]), along(&[])), (Some("D:\\".into()), None, None));
        assert_eq!(names(&["C:\\a b.txt".into(), "C:\\c".into()]), "\"C:\\a b.txt\" \"C:\\c\"");
    }
}
