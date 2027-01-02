//! Reports the window to Windows the way File Explorer does, so "show in folder" in other
//! programs finds it and can point out a file.

use crate::native::shell::{place_of, Entry};
use kit::Win;
use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::IOleWindow_Impl;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Variant::{InitVariantFromBuffer, VARIANT};
use windows::Win32::UI::Controls::LPFNSVADDPROPSHEETPAGE;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::MSG;

/// Files other programs want to have pointed out.
pub type Wishes = Rc<RefCell<Vec<PathBuf>>>;

type Place = Rc<RefCell<Option<Entry>>>;

/// The entries of this window in Windows' list of open folders. Programs look a folder up by its address, and some
/// folders, such as Downloads, have more than one. So there is an entry for each.
pub struct Listing {
    windows: IShellWindows,
    lines: RefCell<Vec<Line>>,
    win: Win,
    message: u32,
    wishes: Wishes,
}

struct Line {
    cookie: i32,
    place: Place,
}

impl Listing {
    /// Posts `message` to `win` whenever there is a new wish. `awaited` is one more address of the folder, which
    /// somebody has made in a way of their own.
    pub fn new(win: Win, folder: &Path, awaited: Option<Entry>, message: u32, wishes: Wishes) -> Result<Self> {
        let windows: IShellWindows = unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)? };
        let listing = Self { windows, lines: RefCell::default(), win, message, wishes };
        listing.moved_to(folder);
        let is_new = |address: &Entry| !Entry::all(folder).iter().any(|other| other.bytes() == address.bytes());
        if let Some(line) = awaited.filter(is_new).and_then(|address| listing.add(address).ok()) {
            listing.lines.borrow_mut().push(line);
        }
        if listing.lines.borrow().is_empty() { Err(E_FAIL.into()) } else { Ok(listing) }
    }

    pub fn moved_to(&self, folder: &Path) {
        let mut lines = self.lines.borrow_mut();
        let addresses = Entry::all(folder);
        let left = addresses.len().min(lines.len());
        for line in lines.drain(left..) {
            let _ = unsafe { self.windows.Revoke(line.cookie) };
        }
        for (i, address) in addresses.into_iter().enumerate() {
            match lines.get(i) {
                Some(line) => self.point(line, address),
                None => lines.extend(self.add(address)),
            }
        }
    }

    fn add(&self, address: Entry) -> Result<Line> {
        let place = Place::default();
        let window: IWebBrowserApp = Window { win: self.win, message: self.message, wishes: self.wishes.clone(), place: place.clone() }.into();
        let cookie = unsafe {
            // A program that waits for this folder looks at the moment of registering, so the
            // folder has to be known before that.
            let _ = self.windows.RegisterPending(GetCurrentThreadId() as i32, &address.location()?, &VARIANT::default(), SWC_BROWSER);
            self.windows.Register(&window, self.win.hwnd.0 as i32, SWC_BROWSER)?
        };
        let line = Line { cookie, place };
        self.point(&line, address);
        Ok(line)
    }

    fn point(&self, line: &Line, address: Entry) {
        if let Ok(place) = unsafe { address.location() } {
            let _ = unsafe { self.windows.OnNavigate(line.cookie, &place) };
        }
        line.place.replace(Some(address));
    }
}

impl Entry {
    /// Every address of a folder. Windows gives a different one for the folders of the user, depending on how it is asked.
    fn all(folder: &Path) -> Vec<Self> {
        let path = HSTRING::from(folder.as_os_str());
        let from_the_desktop = || unsafe {
            let mut item = std::ptr::null_mut();
            SHGetDesktopFolder()?.ParseDisplayName(HWND::default(), None, &path, None, &mut item, std::ptr::null_mut())?;
            Ok(Self(item))
        };
        let as_known = || unsafe {
            let known: IKnownFolderManager = CoCreateInstance(&KnownFolderManager, None, CLSCTX_INPROC_SERVER)?;
            Ok(Self(known.FindFolderFromPath(&path, FFFP_EXACTMATCH)?.GetIDList(0)?))
        };
        let mut all: Vec<Self> = Vec::new();
        for address in [Self::new(folder), from_the_desktop(), as_known()].into_iter().flatten() {
            if !all.iter().any(|other| other.bytes() == address.bytes()) {
                all.push(address);
            }
        }
        all
    }

    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.0 as *const u8, ILGetSize(Some(self.0)) as usize) }
    }

    /// The folder in the form Windows' list of open folders wants it.
    unsafe fn location(&self) -> Result<VARIANT> {
        InitVariantFromBuffer(self.0 as *const _, ILGetSize(Some(self.0)))
    }
}

impl Drop for Listing {
    fn drop(&mut self) {
        for line in self.lines.borrow().iter() {
            let _ = unsafe { self.windows.Revoke(line.cookie) };
        }
    }
}

#[implement(IWebBrowserApp, IServiceProvider, IShellView)]
struct Window {
    win: Win,
    message: u32,
    wishes: Wishes,
    place: Place,
}

/// Methods that belong to these interfaces but that nothing needs from this window.
macro_rules! unsupported {
    ($($name:ident($($kind:ty),*) $(-> $result:ty)?;)*) => {
        $(fn $name(&self $(, _: $kind)*) -> Result<unsupported!(@ $($result)?)> { Err(E_NOTIMPL.into()) })*
    };
    (@) => { () };
    (@ $result:ty) => { $result };
}

impl IServiceProvider_Impl for Window_Impl {
    fn QueryService(&self, _: *const GUID, kind: *const GUID, out: *mut *mut c_void) -> Result<()> {
        let me: IShellView = self.to_interface();
        unsafe { me.query(kind, out).ok() }
    }
}

impl IShellView_Impl for Window_Impl {
    fn SelectItem(&self, item: *const ITEMIDLIST, _: u32) -> Result<()> {
        let place = self.place.borrow();
        let (Some(place), false) = (place.as_ref(), item.is_null()) else { return Ok(()) };
        let whole = Entry(unsafe { ILCombine(Some(place.0), Some(item)) });
        let file: IShellItem = unsafe { SHCreateItemFromIDList(whole.0)? };
        if let Some(path) = unsafe { place_of(&file) } {
            self.wishes.borrow_mut().push(path);
            self.win.post(self.message, 0, 0);
        }
        Ok(())
    }

    fn TranslateAccelerator(&self, _: *const MSG) -> HRESULT {
        E_NOTIMPL
    }

    unsupported! {
        EnableModeless(BOOL);
        UIActivate(u32);
        Refresh();
        CreateViewWindow(Ref<IShellView>, *const FOLDERSETTINGS, Ref<IShellBrowser>, *const RECT) -> HWND;
        DestroyViewWindow();
        GetCurrentInfo() -> FOLDERSETTINGS;
        AddPropertySheetPages(u32, LPFNSVADDPROPSHEETPAGE, LPARAM);
        SaveViewState();
        GetItemObject(&_SVGIO, *const GUID, *mut *mut c_void);
    }
}

impl IOleWindow_Impl for Window_Impl {
    fn GetWindow(&self) -> Result<HWND> {
        Ok(self.win.hwnd)
    }

    unsupported! { ContextSensitiveHelp(BOOL); }
}

impl IDispatch_Impl for Window_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }

    unsupported! {
        GetTypeInfo(u32, u32) -> ITypeInfo;
        GetIDsOfNames(*const GUID, *const PCWSTR, u32, u32, *mut i32);
        Invoke(i32, *const GUID, u32, DISPATCH_FLAGS, *const DISPPARAMS, *mut VARIANT, *mut EXCEPINFO, *mut u32);
    }
}

impl IWebBrowser_Impl for Window_Impl {
    fn Busy(&self) -> Result<VARIANT_BOOL> {
        Ok(false.into())
    }

    fn Document(&self) -> Result<IDispatch> {
        Ok(self.to_interface::<IWebBrowserApp>().into())
    }

    unsupported! {
        GoBack();
        GoForward();
        GoHome();
        GoSearch();
        Navigate(&BSTR, *const VARIANT, *const VARIANT, *const VARIANT, *const VARIANT);
        Refresh();
        Refresh2(*const VARIANT);
        Stop();
        Application() -> IDispatch;
        Parent() -> IDispatch;
        Container() -> IDispatch;
        TopLevelContainer() -> VARIANT_BOOL;
        Type() -> BSTR;
        Left() -> i32;
        SetLeft(i32);
        Top() -> i32;
        SetTop(i32);
        Width() -> i32;
        SetWidth(i32);
        Height() -> i32;
        SetHeight(i32);
        LocationName() -> BSTR;
        LocationURL() -> BSTR;
    }
}

impl IWebBrowserApp_Impl for Window_Impl {
    fn HWND(&self) -> Result<SHANDLE_PTR> {
        Ok(SHANDLE_PTR(self.win.hwnd.0 as isize))
    }

    fn Visible(&self) -> Result<VARIANT_BOOL> {
        Ok(self.win.visible().into())
    }

    unsupported! {
        Quit();
        ClientToWindow(*mut i32, *mut i32);
        PutProperty(&BSTR, &VARIANT);
        GetProperty(&BSTR) -> VARIANT;
        Name() -> BSTR;
        FullName() -> BSTR;
        Path() -> BSTR;
        SetVisible(VARIANT_BOOL);
        StatusBar() -> VARIANT_BOOL;
        SetStatusBar(VARIANT_BOOL);
        StatusText() -> BSTR;
        SetStatusText(&BSTR);
        ToolBar() -> i32;
        SetToolBar(i32);
        MenuBar() -> VARIANT_BOOL;
        SetMenuBar(VARIANT_BOOL);
        FullScreen() -> VARIANT_BOOL;
        SetFullScreen(VARIANT_BOOL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kit::{Canvas, Event, View};
    use windows::Win32::UI::WindowsAndMessaging::*;

    struct Blank;

    impl View for Blank {
        fn event(&mut self, _: Win, _: Event) {}

        fn frame(&mut self, _: Win, _: &mut Canvas, _: f32) -> bool {
            false
        }
    }

    #[test]
    fn folders_of_the_user_have_several_addresses() {
        unsafe { windows::Win32::System::Ole::OleInitialize(None).unwrap() };
        let downloads = crate::native::shell::known_folder(&FOLDERID_Downloads).unwrap();
        let addresses = Entry::all(&downloads);
        assert!(addresses.len() > 1);
        let leads_there = |address: &Entry| unsafe { SHCreateItemFromIDList::<IShellItem>(address.0) }.is_ok_and(|item| unsafe { place_of(&item) } == Some(downloads.clone()));
        assert!(addresses.iter().all(leads_there));
        assert_eq!(Entry::all(Path::new("C:\\Windows")).len(), 1);
    }

    fn in_short(path: &Path) -> Entry {
        Entry(unsafe { SHSimpleIDListFromPath(&HSTRING::from(path.as_os_str())) })
    }

    #[test]
    fn windows_finds_the_listed_folder() {
        finds(&own_folder("listed"), None, |file| Entry::new(file).unwrap());
    }

    /// Some programs make the address without asking the disk, and it lacks the dates then.
    #[test]
    fn windows_finds_a_folder_by_the_address_of_whoever_waits() {
        let folder = own_folder("awaited");
        assert!(!Entry::all(&folder).iter().any(|other| other.bytes() == in_short(&folder).bytes()));
        finds(&folder, Some(in_short(&folder)), in_short);
    }

    /// Windows takes any window that shows the folder, so no two tests may share one.
    fn own_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("kfiles-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn finds(folder: &Path, awaited: Option<Entry>, address: fn(&Path) -> Entry) {
        unsafe { windows::Win32::System::Ole::OleInitialize(None).unwrap() };
        kit::window::init();
        let win = Win::overlay("kfiles test", WINDOW_EX_STYLE(0), Box::new(Blank)).unwrap();
        let wishes = Wishes::default();
        let listing = Listing::new(win, folder, awaited, WM_APP, wishes.clone()).unwrap();
        let file = folder.join("wish.txt");
        std::fs::write(&file, "text").unwrap();
        let wanted = file.clone();
        let asking = std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let start = std::time::Instant::now();
            let item = address(&wanted);
            (SHOpenFolderAndSelectItems(item.0, None, 0), start.elapsed())
        });
        let start = std::time::Instant::now();
        while !asking.is_finished() && start.elapsed().as_secs() < 3 {
            let mut message = MSG::default();
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&message) };
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(asking.is_finished(), "Windows does not find the window");
        println!("{:?}, wishes {:?}", asking.join().unwrap(), wishes.borrow());
        assert_eq!(*wishes.borrow(), [file]);
        drop(listing);
        std::fs::remove_dir_all(folder).unwrap();
        win.close();
    }
}
