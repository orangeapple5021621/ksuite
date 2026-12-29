//! Whose window comes when a program asks for files: `who`, on a desktop nobody sees. Every line is one way of asking.
//! `who late LIBRARY` registers the library only after the first question, as when the suite is installed meanwhile.

use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// `ONLY` picks the questions that have this in their name.
fn is_wanted(title: &str) -> bool {
    std::env::var("ONLY").map_or(true, |only| title.contains(&only))
}

/// Prints what a window is made of.
unsafe fn parts(window: HWND, depth: usize) {
    let (mut class, mut text) = ([0u16; 64], [0u16; 120]);
    let length = GetClassNameW(window, &mut class) as usize;
    let class = String::from_utf16_lossy(&class[..length]);
    let length = SendMessageW(window, WM_GETTEXT, Some(WPARAM(120)), Some(LPARAM(text.as_mut_ptr() as isize))).0 as usize;
    println!("{:depth$}{class} id {} {} {:?}", "", GetDlgCtrlID(window), if IsWindowVisible(window).as_bool() { "" } else { "hidden" }, String::from_utf16_lossy(&text[..length]), depth = depth * 2);
    let mut child = GetWindow(window, GW_CHILD);
    while let Ok(part) = child {
        parts(part, depth + 1);
        child = GetWindow(part, GW_HWNDNEXT);
    }
}

/// Waits for a window with this title, sends it away and tells whose it was, and how long Windows' own was seen.
fn dismiss(title: String) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || unsafe {
        let (start, mut seen) = (Instant::now(), None::<Instant>);
        let mut flash = String::new();
        while start.elapsed().as_secs() < 12 {
            if let Ok(window) = FindWindowW(w!("ksuite"), &HSTRING::from(&title)) {
                while IsWindow(Some(window)).as_bool() {
                    std::thread::sleep(Duration::from_millis(300));
                    let _ = PostMessageW(Some(window), WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
                }
                return format!("Files{flash}");
            }
            if let Ok(window) = FindWindowW(w!("#32770"), &HSTRING::from(&title)) {
                // The bar makes the window transparent before it brings Files instead.
                let mut alpha = 255;
                let _ = GetLayeredWindowAttributes(window, None, Some(&mut alpha), None);
                let is_seen = IsWindowVisible(window).as_bool() && alpha > 0;
                match seen {
                    None if is_seen => seen = Some(Instant::now()),
                    Some(since) if !is_seen => (seen, flash) = (None, format!(", Windows' for {} ms", since.elapsed().as_millis())),
                    Some(since) if since.elapsed().as_secs() >= 2 => {
                        if std::env::var_os("LOOK").is_some() {
                            parts(window, 0);
                        }
                        let _ = PostMessageW(Some(window), WM_COMMAND, WPARAM(2), LPARAM(0));
                        return "WINDOWS".into();
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        "nobody".into()
    })
}

/// Asks, does something that leaves nobody to answer to, and tells how long Files stays after that.
unsafe fn leave(title: &'static str, ask: impl FnOnce() + Send + 'static, go: impl FnOnce()) {
    if !is_wanted(title) {
        return;
    }
    std::thread::spawn(ask);
    let find = || FindWindowW(w!("ksuite"), &HSTRING::from(title));
    let within = |seconds: u64, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() && start.elapsed().as_secs() < seconds {
            std::thread::sleep(Duration::from_millis(5));
        }
        done().then_some(start.elapsed())
    };
    let came = within(12, &|| find().is_ok_and(|window| IsWindowVisible(window).as_bool()));
    go();
    match came.and_then(|_| within(5, &|| find().is_err())) {
        Some(time) => println!("Files    {title}: gone after {} ms", time.as_millis()),
        None => println!("{title}: {}", if came.is_some() { "STAYS" } else { "nobody" }),
    }
}

unsafe fn modern(title: &str, options: FILEOPENDIALOGOPTIONS, owner: Option<HWND>, set: impl Fn(&IFileOpenDialog)) {
    if !is_wanted(title) {
        return;
    }
    let user = dismiss(title.into());
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).unwrap();
    dialog.SetOptions(options).unwrap();
    dialog.SetTitle(&HSTRING::from(title)).unwrap();
    set(&dialog);
    let end = dialog.Show(owner).map_err(|e| e.code());
    println!("{:<8} {title}: {end:?}", user.join().unwrap());
}

unsafe extern "system" fn watches(_: HWND, _: u32, _: WPARAM, _: LPARAM) -> usize {
    0
}

unsafe fn old(title: &str, flags: OPEN_FILENAME_FLAGS, size: usize, wide: bool) {
    if !is_wanted(title) {
        return;
    }
    let user = dismiss(title.into());
    if wide {
        let (mut name, title) = ([0u16; 2000], HSTRING::from(title));
        name[..8].copy_from_slice(&"note.txt".encode_utf16().collect::<Vec<_>>());
        let mut ask = OPENFILENAMEW { lStructSize: size as u32, lpstrFile: PWSTR(name.as_mut_ptr()), nMaxFile: 2000, lpstrFilter: w!("Text files\0*.txt;*.log\0All files\0*.*\0"), lpstrTitle: PCWSTR(title.as_ptr()), Flags: flags, lpfnHook: flags.contains(OFN_ENABLEHOOK).then_some(watches as _), ..Default::default() };
        if title.to_string().contains("saves") {
            let _ = GetSaveFileNameW(&mut ask);
        } else {
            let _ = GetOpenFileNameW(&mut ask);
        }
    } else {
        let (mut name, title) = ([0u8; 2000], format!("{title}\0"));
        let mut ask = OPENFILENAMEA { lStructSize: size as u32, lpstrFile: PSTR(name.as_mut_ptr()), nMaxFile: 2000, lpstrTitle: PCSTR(title.as_ptr()), Flags: flags, ..Default::default() };
        let _ = GetOpenFileNameA(&mut ask);
    }
    println!("{:<8} {title}", user.join().unwrap());
}

unsafe fn late(library: &str) {
    let many = FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST;
    modern("before", many, None, |_| {});
    for kind in [FileOpenDialog, FileSaveDialog] {
        let key = format!("Software\\Classes\\CLSID\\{{{kind:?}}}\\InprocServer32");
        for (name, value) in [("", library), ("ThreadingModel", "Apartment")] {
            let value: Vec<u16> = value.encode_utf16().chain([0]).collect();
            RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(&key), &HSTRING::from(name), REG_SZ.0, Some(value.as_ptr().cast()), value.len() as u32 * 2).ok().unwrap();
        }
    }
    modern("after", many, None, |_| {});
    CoFreeUnusedLibrariesEx(0, None);
    modern("after a tidy-up", many, None, |_| {});
    let user = dismiss("saving".into());
    let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).unwrap();
    dialog.SetTitle(w!("saving")).unwrap();
    let _ = dialog.Show(None);
    println!("{:<8} saving, asked for the first time", user.join().unwrap());
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        if arguments == ["asks"] {
            let mut name = [0u16; 2000];
            let mut ask = OPENFILENAMEW { lStructSize: size_of::<OPENFILENAMEW>() as u32, lpstrFile: PWSTR(name.as_mut_ptr()), nMaxFile: 2000, lpstrTitle: w!("the program ends"), Flags: OFN_EXPLORER, ..Default::default() };
            let _ = GetOpenFileNameW(&mut ask);
            return;
        }
        if let [_, library] = &arguments[..] {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
            return late(library);
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
        let owner = CreateWindowExW(Default::default(), w!("STATIC"), w!("asker"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 1200, 800, None, None, None, None).unwrap();
        let many = FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST;
        modern("one file", FOS_FILEMUSTEXIST, None, |_| {});
        modern("many files", many, Some(owner), |_| {});
        modern("not only files on disk", many | FOS_ALLNONSTORAGEITEMS, Some(owner), |_| {});
        modern("files and folders", many | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOVALIDATE, Some(owner), |_| {});
        modern("a page of its own", many, Some(owner), |dialog| _ = dialog.cast::<IFileDialogCustomize>().map(|page| page.AddText(1, w!("Note"))));
        modern("a choice of its own", many, Some(owner), |dialog| _ = dialog.cast::<IFileDialogCustomize>().map(|page| page.AddCheckButton(1, w!("Own option"), true)));
        let other = std::thread::spawn(move || {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            modern("a helper thread", many, None, |_| {});
        });
        other.join().unwrap();
        modern("a folder", FOS_PICKFOLDERS, None, |_| {});
        let user = dismiss("saving".into());
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).unwrap();
        dialog.SetTitle(w!("saving")).unwrap();
        dialog.SetFileName(w!("name.txt")).unwrap();
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Text"), pszSpec: w!("*.txt;*.log") }, COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") }]).unwrap();
        let _ = dialog.Show(None);
        println!("{:<8} saving", user.join().unwrap());
        old("old", OFN_EXPLORER | OFN_ALLOWMULTISELECT, size_of::<OPENFILENAMEW>(), true);
        old("old, saves", OFN_EXPLORER | OFN_OVERWRITEPROMPT, size_of::<OPENFILENAMEW>(), true);
        old("old letters", OFN_EXPLORER, size_of::<OPENFILENAMEA>(), false);
        old("the look of 2000", OFN_EXPLORER | OFN_ENABLEHOOK | OFN_ENABLESIZING | OFN_ALLOWMULTISELECT, size_of::<OPENFILENAMEW>(), true);
        old("the look of 2000, saves", OFN_EXPLORER | OFN_ENABLEHOOK, size_of::<OPENFILENAMEW>(), true);
        old("the look of 3.1", OFN_ALLOWMULTISELECT | OFN_ENABLEHOOK, size_of::<OPENFILENAMEW>(), true);
        let (tell, told) = std::sync::mpsc::channel();
        let ask = move || _ = tell.send(std::process::Command::new(std::env::current_exe().unwrap()).arg("asks").spawn().unwrap());
        leave("the program ends", ask, || _ = told.recv().unwrap().kill());
        let (tell, told) = std::sync::mpsc::channel();
        let ask = move || {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
            let owner = CreateWindowExW(Default::default(), w!("STATIC"), w!("short-lived"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 600, 400, None, None, None, None).unwrap();
            tell.send(owner.0 as isize).unwrap();
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).unwrap();
            dialog.SetTitle(w!("its window goes")).unwrap();
            let end = dialog.Show(Some(owner)).map_err(|e| e.code());
            println!("         its window goes: {end:?}");
        };
        leave("its window goes", ask, || _ = PostMessageW(Some(HWND(told.recv().unwrap() as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)));
    }
}
