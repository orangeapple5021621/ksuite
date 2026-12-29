//! Stands in for a program that saves and opens files: `ask FOLDER`, best on a desktop nobody sees.
//! Uses the library next to it without registering anything, and answers the window itself.

use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

enum Press {
    Text(&'static str),
    Key(VIRTUAL_KEY),
    Wait(u64),
}

use Press::*;

/// Types into the window with this title as soon as it is there. Returns how long it took to come.
fn answer(title: &'static str, presses: Vec<Press>) -> std::thread::JoinHandle<Option<(Duration, isize, bool)>> {
    std::thread::spawn(move || unsafe {
        let start = Instant::now();
        let window = loop {
            match FindWindowW(w!("ksuite"), &HSTRING::from(title)) {
                Ok(window) if IsWindowVisible(window).as_bool() => break window,
                _ if start.elapsed().as_secs() > 6 => return None,
                _ => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        let took = start.elapsed();
        let owner = GetWindow(window, GW_OWNER).unwrap_or_default();
        let shut = !owner.is_invalid() && !IsWindowEnabled(owner).as_bool();
        std::thread::sleep(Duration::from_millis(250));
        for press in presses {
            match press {
                Text(text) => text.encode_utf16().for_each(|c| _ = PostMessageW(Some(window), WM_CHAR, WPARAM(c as usize), LPARAM(0))),
                Key(key) => _ = PostMessageW(Some(window), WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(0)),
                Wait(ms) => std::thread::sleep(Duration::from_millis(ms)),
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        Some((took, owner.0 as isize, shut))
    })
}

fn path(item: &IShellItem) -> String {
    unsafe { item.GetDisplayName(SIGDN_FILESYSPATH).unwrap().to_string().unwrap() }
}

fn folder(path: &Path) -> IShellItem {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None).unwrap() }
}

#[implement(IFileDialogEvents)]
struct Picky(std::cell::Cell<u32>);

impl IFileDialogEvents_Impl for Picky_Impl {
    fn OnFileOk(&self, dialog: Ref<IFileDialog>) -> Result<()> {
        let choice = path(&unsafe { dialog.ok()?.GetResult()? });
        self.0.set(self.0.get() + 1);
        println!("  the program looks at {choice}");
        Ok(())
    }
    fn OnFolderChanging(&self, _: Ref<IFileDialog>, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn OnFolderChange(&self, _: Ref<IFileDialog>) -> Result<()> {
        Ok(())
    }
    fn OnSelectionChange(&self, _: Ref<IFileDialog>) -> Result<()> {
        Ok(())
    }
    fn OnShareViolation(&self, _: Ref<IFileDialog>, _: Ref<IShellItem>) -> Result<FDE_SHAREVIOLATION_RESPONSE> {
        Ok(FDESVR_DEFAULT)
    }
    fn OnTypeChange(&self, _: Ref<IFileDialog>) -> Result<()> {
        Ok(())
    }
    fn OnOverwrite(&self, _: Ref<IFileDialog>, _: Ref<IShellItem>) -> Result<FDE_OVERWRITE_RESPONSE> {
        Ok(FDEOR_DEFAULT)
    }
}

unsafe fn register(library: HMODULE, kind: &GUID) {
    type Entrance = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut std::ffi::c_void) -> HRESULT;
    let entrance: Entrance = std::mem::transmute(GetProcAddress(library, s!("DllGetClassObject")).unwrap());
    let mut maker = std::ptr::null_mut();
    entrance(kind, &IUnknown::IID, &mut maker).unwrap();
    CoRegisterClassObject(kind, &IUnknown::from_raw(maker), CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE).unwrap();
}

fn main() {
    let place = PathBuf::from(std::env::args().nth(1).unwrap());
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
        let library = LoadLibraryW(&HSTRING::from(std::env::current_exe().unwrap().parent().unwrap().join("../kpick.dll").canonicalize().unwrap().to_str().unwrap().trim_start_matches(r"\\?\"))).unwrap();
        register(library, &FileSaveDialog);
        register(library, &FileOpenDialog);
        let owner = CreateWindowExW(Default::default(), w!("STATIC"), w!("asker"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 1200, 800, None, None, None, None).unwrap();
        let types = [COMDLG_FILTERSPEC { pszName: w!("PNG picture"), pszSpec: w!("*.png") }, COMDLG_FILTERSPEC { pszName: w!("Text"), pszSpec: w!("*.txt;*.log") }, COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") }];

        let save = |title: PCWSTR, name: PCWSTR| {
            let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).unwrap();
            dialog.SetOptions(FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM).unwrap();
            dialog.SetTitle(title).unwrap();
            dialog.SetFileName(name).unwrap();
            dialog.SetFolder(&folder(&place)).unwrap();
            dialog.SetFileTypes(&types).unwrap();
            dialog.SetFileTypeIndex(1).unwrap();
            dialog.SetDefaultExtension(w!("png")).unwrap();
            dialog
        };
        let open = |title: PCWSTR, options| {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).unwrap();
            dialog.SetOptions(options).unwrap();
            dialog.SetTitle(title).unwrap();
            dialog.SetFolder(&folder(&place)).unwrap();
            dialog
        };

        // A new file under the suggested name.
        let user = answer("One", vec![Key(VK_RETURN)]);
        let dialog = save(w!("One"), w!("new.png"));
        println!("suggested name: {:?} -> {} (type {}), window {:?}", dialog.Show(Some(owner)), path(&dialog.GetResult().unwrap()), dialog.GetFileTypeIndex().unwrap(), user.join().unwrap());
        println!("  asker works again: {}, name {}", IsWindowEnabled(owner).as_bool(), dialog.GetFileName().unwrap().to_string().unwrap());

        // Another name without an ending, and a program that looks at it first.
        let user = answer("Two", vec![Text("other name"), Key(VK_END), Key(VK_BACK), Key(VK_BACK), Key(VK_BACK), Key(VK_BACK), Key(VK_RETURN)]);
        let dialog = save(w!("Two"), w!("new.png"));
        let picky: IFileDialogEvents = Picky(Default::default()).into();
        let cookie = dialog.Advise(&picky).unwrap();
        println!("typed name: {:?} -> {}", dialog.Show(Some(owner)), path(&dialog.GetResult().unwrap()));
        dialog.Unadvise(cookie).unwrap();
        user.join().unwrap();

        // An existing file: asked about once, then replaced.
        std::fs::write(place.join("there.png"), "x").unwrap();
        let (tell, told) = channel();
        let user = answer("Three", vec![Key(VK_RETURN), Wait(500), Key(VK_RETURN)]);
        let dialog = save(w!("Three"), w!("there.png"));
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(520));
            let _ = tell.send(FindWindowW(w!("ksuite"), w!("Three")).is_ok());
        });
        println!("existing file: {:?} -> {}, still asked after the first Enter: {:?}", dialog.Show(Some(owner)), path(&dialog.GetResult().unwrap()), told.recv());
        user.join().unwrap();
        println!("  it was not touched: {}", std::fs::read_to_string(place.join("there.png")).unwrap() == "x");

        // Changing one's mind.
        let user = answer("Four", vec![Key(VK_ESCAPE)]);
        println!("cancelled: {:?}", save(w!("Four"), w!("x.png")).Show(Some(owner)));
        user.join().unwrap();

        // Opening one file, several, and a folder.
        let user = answer("Five", vec![Text("there"), Key(VK_RETURN)]);
        let dialog = open(w!("Five"), FOS_FORCEFILESYSTEM);
        println!("open: {:?} -> {}", dialog.Show(Some(owner)), path(&dialog.GetResult().unwrap()));
        user.join().unwrap();
        let user = answer("Six", vec![Key(VK_HOME), Key(VK_END), Key(VK_RETURN)]);
        let dialog = open(w!("Six"), FOS_FORCEFILESYSTEM | FOS_ALLOWMULTISELECT);
        println!("open several: {:?} -> {} file(s)", dialog.Show(Some(owner)), dialog.GetResults().unwrap().GetCount().unwrap());
        user.join().unwrap();
        let user = answer("Seven", vec![Key(VK_RETURN)]);
        let dialog = open(w!("Seven"), FOS_PICKFOLDERS);
        println!("folder: {:?} -> {}", dialog.Show(None), path(&dialog.GetResult().unwrap()));
        user.join().unwrap();

        // A program with controls of its own gets Windows' window.
        let dialog = save(w!("Eight"), w!("x.png"));
        dialog.cast::<IFileDialogCustomize>().unwrap().AddCheckButton(1, w!("Own option"), true).unwrap();
        let user = std::thread::spawn(|| {
            let start = Instant::now();
            while start.elapsed().as_secs() < 6 {
                if let Ok(window) = FindWindowW(w!("#32770"), w!("Eight")) {
                    std::thread::sleep(Duration::from_millis(500));
                    let _ = PostMessageW(Some(window), WM_COMMAND, WPARAM(2), LPARAM(0));
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        });
        println!("own controls: {:?}, Windows' window came: {}", dialog.Show(Some(owner)), user.join().unwrap());

        // The way older programs ask.
        let user = std::thread::spawn(|| {
            let start = Instant::now();
            while start.elapsed().as_secs() < 6 {
                if let Ok(window) = FindWindowW(w!("ksuite"), w!("Nine")) {
                    std::thread::sleep(Duration::from_millis(300));
                    let _ = PostMessageW(Some(window), WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
                    return "Files";
                }
                if let Ok(window) = FindWindowW(w!("#32770"), w!("Nine")) {
                    std::thread::sleep(Duration::from_millis(500));
                    let _ = PostMessageW(Some(window), WM_COMMAND, WPARAM(2), LPARAM(0));
                    return "Windows";
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            "nothing"
        });
        let mut name = [0u16; 300];
        let mut old = windows::Win32::UI::Controls::Dialogs::OPENFILENAMEW {
            lStructSize: size_of::<windows::Win32::UI::Controls::Dialogs::OPENFILENAMEW>() as u32,
            hwndOwner: owner,
            lpstrFile: PWSTR(name.as_mut_ptr()),
            nMaxFile: 300,
            lpstrTitle: w!("Nine"),
            Flags: windows::Win32::UI::Controls::Dialogs::OFN_EXPLORER,
            ..Default::default()
        };
        let _ = windows::Win32::UI::Controls::Dialogs::GetSaveFileNameW(&mut old);
        println!("the old way shows the window of {}", user.join().unwrap());
    }
}
