//! Tests `kshell --fill`, which answers Windows' own windows with Files: `fill KSHELL FOLDER`, where nobody works.
//! It has to run where the suite is not registered, or its library would answer first.

use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Presses a button of the newer kind of message box.
const CLICK: u32 = WM_USER + 102;

fn find(class: PCWSTR, title: &str, seconds: u64) -> Option<HWND> {
    let start = Instant::now();
    while start.elapsed().as_secs() < seconds {
        if let Some(window) = unsafe { FindWindowW(class, &HSTRING::from(title)) }.ok().filter(|w| unsafe { IsWindowVisible(*w) }.as_bool()) {
            return Some(window);
        }
        sleep(Duration::from_millis(5));
    }
    None
}

/// Lets the bar's helper take over the window with this title, and types into Files. A letter stands for itself,
/// `\n` for Enter, `\u{1b}` for Escape, `\t` for "choose everything", `|` for a pause.
fn user(kshell: &str, title: &'static str, typed: &'static str) -> std::thread::JoinHandle<String> {
    let kshell = kshell.to_string();
    std::thread::spawn(move || {
        let Some(window) = find(w!("#32770"), title, 8) else { return "no window of Windows".into() };
        let start = Instant::now();
        let mut helper = Command::new(kshell).args(["--fill", &(window.0 as isize).to_string()]).spawn().unwrap();
        let mut said = String::new();
        for part in typed.split('/') {
            let Some(files) = find(w!("ksuite"), title, 5) else {
                said += "no Files; ";
                break;
            };
            said += &format!("Files after {} ms; ", start.elapsed().as_millis());
            sleep(Duration::from_millis(500));
            if unsafe { GetForegroundWindow() } != files {
                said += "NOT IN FRONT; ";
            }
            for letter in part.chars() {
                let post = |message, w: usize| _ = unsafe { PostMessageW(Some(files), message, WPARAM(w), LPARAM(0)) };
                match letter {
                    '\n' => post(WM_KEYDOWN, VK_RETURN.0 as usize),
                    '\u{1b}' => post(WM_KEYDOWN, VK_ESCAPE.0 as usize),
                    '|' => sleep(Duration::from_millis(400)),
                    '\t' => {
                        post(WM_KEYDOWN, VK_HOME.0 as usize);
                        unsafe {
                            keybd_event(VK_SHIFT.0 as u8, 0, Default::default(), 0);
                            sleep(Duration::from_millis(50));
                            post(WM_KEYDOWN, VK_END.0 as usize);
                            sleep(Duration::from_millis(50));
                            keybd_event(VK_SHIFT.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                        }
                    }
                    letter => post(WM_CHAR, letter as usize),
                }
                sleep(Duration::from_millis(40));
            }
            // Windows asks whether to replace the file: the first time no, then yes.
            if let Some(question) = find(w!("#32770"), "Confirm Save As", 1) {
                let yes = said.contains("asked");
                said += "Windows asked; ";
                unsafe { _ = PostMessageW(Some(question), CLICK, WPARAM(if yes { 6 } else { 7 }), LPARAM(0)) };
            }
        }
        let ended = (0..100).any(|_| {
            sleep(Duration::from_millis(50));
            helper.try_wait().is_ok_and(|end| end.is_some())
        });
        if let Some(left) = find(w!("#32770"), title, 1) {
            said += "Windows' window is still there; ";
            unsafe { _ = PostMessageW(Some(left), WM_COMMAND, WPARAM(2), LPARAM(0)) };
        }
        said + if ended { "helper done" } else { "HELPER HANGS" }
    })
}

unsafe fn path(item: Result<IShellItem>) -> String {
    item.and_then(|item| item.GetDisplayName(SIGDN_FILESYSPATH)).map_or_else(|e| e.message(), |text| text.to_string().unwrap())
}

unsafe fn open(title: &'static str, options: FILEOPENDIALOGOPTIONS, folder: &Path, set: impl Fn(&IFileOpenDialog)) -> IFileOpenDialog {
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).unwrap();
    dialog.SetOptions(options).unwrap();
    dialog.SetTitle(&HSTRING::from(title)).unwrap();
    let place: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder.as_os_str()), None).unwrap();
    dialog.SetFolder(&place).unwrap();
    set(&dialog);
    dialog
}

/// `fill KSHELL FOLDER TESTS`, such as `open` or `save`.
fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let wants = |test: &str| arguments.get(2).is_none_or(|tests| tests == test);
    let (kshell, folder) = (&arguments[0], Path::new(&arguments[1]));
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder.join("Inner")).unwrap();
    for name in ["one.png", "two words.png", "three.txt", "Inner/three.txt"] {
        std::fs::write(folder.join(name), name).unwrap();
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
        let owner = CreateWindowExW(Default::default(), w!("STATIC"), w!("asker"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 60, 60, 800, 600, None, None, None, None).unwrap();

        if wants("open") {
            let hand = user(kshell, "Pick one", "three\n");
            let dialog = open("Pick one", FOS_FILEMUSTEXIST, folder, |_| {});
            println!("one: {:?} {} | {}", dialog.Show(Some(owner)).is_ok(), path(dialog.GetResult()), hand.join().unwrap());

            let pictures = [COMDLG_FILTERSPEC { pszName: w!("All (*.*)"), pszSpec: w!("*.*") }, COMDLG_FILTERSPEC { pszName: w!("Pictures (*.png;*.jpg)"), pszSpec: w!("*.png;*.jpg") }];
            let hand = user(kshell, "Pick several", "\t|\n");
            let dialog = open("Pick several", FOS_FILEMUSTEXIST | FOS_ALLOWMULTISELECT, folder, |dialog| {
                dialog.SetFileTypes(&pictures).unwrap();
                dialog.SetFileTypeIndex(2).unwrap();
            });
            let done = dialog.Show(Some(owner)).is_ok();
            let names: Vec<String> = dialog.GetResults().map_or(Vec::new(), |all| (0..all.GetCount().unwrap()).map(|i| path(all.GetItemAt(i))).collect());
            println!("several: {done} {names:?} | {}", hand.join().unwrap());

        }
        if wants("folder") {
            let hand = user(kshell, "Pick a folder", "Inner|\n|\n");
            let dialog = open("Pick a folder", FOS_PICKFOLDERS, folder, |_| {});
            println!("folder: {:?} {} | {}", dialog.Show(Some(owner)).is_ok(), path(dialog.GetResult()), hand.join().unwrap());

            let hand = user(kshell, "Pick none", "\u{1b}");
            println!("cancelled: {:?} | {}", open("Pick none", FOS_FILEMUSTEXIST, folder, |_| {}).Show(None), hand.join().unwrap());

        }
        if wants("extras") {
            let hand = user(kshell, "Pick with extras", "");
            let dialog = open("Pick with extras", FOS_FILEMUSTEXIST, folder, |dialog| dialog.cast::<IFileDialogCustomize>().unwrap().AddCheckButton(1, w!("Own option"), true).unwrap());
            println!("extras: {:?} | {}", dialog.Show(None).is_ok(), hand.join().unwrap());

        }
        let save = |title: &'static str, name: &str, typed: &'static str| {
            let hand = user(kshell, title, typed);
            let mut file = [0u16; 2000];
            let given: Vec<u16> = name.encode_utf16().collect();
            file[..given.len()].copy_from_slice(&given);
            let (title, start) = (HSTRING::from(title), HSTRING::from(folder.as_os_str()));
            let mut ask = OPENFILENAMEW {
                lStructSize: size_of::<OPENFILENAMEW>() as u32,
                hwndOwner: owner,
                lpstrFile: PWSTR(file.as_mut_ptr()),
                nMaxFile: 2000,
                lpstrFilter: w!("Text (*.txt)\0*.txt\0Logs (*.log)\0*.log\0"),
                nFilterIndex: 1,
                lpstrInitialDir: PCWSTR(start.as_ptr()),
                lpstrTitle: PCWSTR(title.as_ptr()),
                lpstrDefExt: w!("txt"),
                Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT,
                ..Default::default()
            };
            let done = GetSaveFileNameW(&mut ask).as_bool();
            println!("{title}: {done} {} type {} | {}", ask.lpstrFile.to_string().unwrap(), ask.nFilterIndex, hand.join().unwrap());
        };
        if wants("save") {
            save("Save new", "fresh", "\n");
            save("Save over", "three.txt", "\n/\n");
        }
    }
}
