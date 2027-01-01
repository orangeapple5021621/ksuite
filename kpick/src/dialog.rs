//! The objects that programs talk to. Everything they set also reaches Windows' own version,
//! which takes over as soon as a program adds buttons or lists of its own.

use crate::files::{self, Answer};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::{COMDLG_FILTERSPEC, ITEMIDLIST};
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, RemovePropW, SetPropW, GA_ROOT};

#[implement(IFileOpenDialog, IFileDialog2, IFileDialogCustomize)]
pub struct Opener(pub State);

#[implement(IFileSaveDialog, IFileDialog2, IFileDialogCustomize)]
pub struct Saver(pub State);

pub struct State {
    windows: IFileDialog,
    saves: bool,
    /// The program added controls that only Windows' version can show.
    custom: Cell<bool>,
    asked: RefCell<Asked>,
    listeners: RefCell<Vec<(u32, IFileDialogEvents)>>,
    /// What the user chose; empty until then, and when Windows' version was shown.
    chosen: RefCell<Vec<PathBuf>>,
    kind: Cell<u32>,
}

#[derive(Default)]
struct Asked {
    folder: Option<PathBuf>,
    usual: Option<PathBuf>,
    name: String,
    title: String,
    button: String,
    ending: Option<String>,
    types: Vec<(String, String)>,
}

impl State {
    pub fn new(windows: IFileDialog, saves: bool) -> Self {
        Self {
            windows,
            saves,
            custom: Cell::new(false),
            asked: RefCell::default(),
            listeners: RefCell::default(),
            chosen: RefCell::default(),
            kind: Cell::new(1),
        }
    }

    fn request(&self, owner: HWND, options: FILEOPENDIALOGOPTIONS) -> String {
        let asked = self.asked.borrow();
        let has = |option: FILEOPENDIALOGOPTIONS| options.0 & option.0 != 0;
        let mode = match self.saves {
            true => "save",
            _ if has(FOS_PICKFOLDERS) => "folder",
            _ if has(FOS_ALLOWMULTISELECT) => "many",
            _ => "open",
        };
        let program = std::env::current_exe().ok().and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()));
        let title = if !asked.title.is_empty() { &asked.title } else if self.saves { "Save as" } else { "Open" };
        let path = |path: &Option<PathBuf>| path.as_ref().map(|p| p.to_string_lossy().into_owned());
        let mut lines = vec![
            ("mode", Some(mode.to_string())),
            ("owner", Some((owner.0 as isize).to_string())),
            ("program", program),
            ("title", Some(title.to_string())),
            ("button", Some(asked.button.clone())),
            ("folder", path(&asked.folder)),
            ("usual", path(&asked.usual)),
            ("name", Some(asked.name.clone())),
            ("ending", asked.ending.clone()),
            ("kind", Some(self.kind.get().saturating_sub(1).to_string())),
            ("overwrite", has(FOS_OVERWRITEPROMPT).then(|| "yes".into())),
        ];
        let clean = |text: &str| text.replace(['\t', '\r', '\n'], " ");
        let mut request = String::new();
        for (word, value) in lines.drain(..).filter_map(|(word, value)| Some((word, value?))) {
            request += &format!("{word}\t{}\n", clean(&value));
        }
        for (label, patterns) in &asked.types {
            request += &format!("type\t{}\t{}\n", clean(label), clean(patterns));
        }
        request
    }

    fn show(&self, owner: HWND, me: &IFileDialog) -> Result<()> {
        self.chosen.take();
        let options = unsafe { self.windows.GetOptions() }.unwrap_or_default();
        if self.custom.get() {
            return self.show_windows(owner);
        }
        loop {
            match files::ask(owner, &self.request(owner, options)) {
                Answer::Picked(kind, paths) => {
                    self.kind.set(kind + 1);
                    if let Some(path) = paths.first() {
                        let mut asked = self.asked.borrow_mut();
                        asked.folder = path.parent().map(Path::to_path_buf);
                        asked.name = name_of(path);
                    }
                    self.chosen.replace(paths);
                    if self.is_welcome(me) {
                        return Ok(());
                    }
                    self.chosen.take();
                }
                Answer::Cancelled => return Err(HRESULT::from_win32(ERROR_CANCELLED.0).into()),
                Answer::None => return self.show_windows(owner),
            }
        }
    }

    /// The bar would put Files in the place of this one as well, if the window that asks did not say otherwise.
    fn show_windows(&self, owner: HWND) -> Result<()> {
        let asks = unsafe { GetAncestor(owner, GA_ROOT) };
        let _ = unsafe { SetPropW(asks, files::WINDOWS_OWN, Some(HANDLE(1 as *mut _))) };
        let result = unsafe { self.windows.Show(Some(owner)) };
        let _ = unsafe { RemovePropW(asks, files::WINDOWS_OWN) };
        result
    }

    /// Programs may look at the choice and send the user back for another.
    fn is_welcome(&self, me: &IFileDialog) -> bool {
        let listeners: Vec<IFileDialogEvents> = self.listeners.borrow().iter().map(|(_, listener)| listener.clone()).collect();
        listeners.iter().all(|l| unsafe { (l.vtable().OnFileOk)(l.as_raw(), me.as_raw()) } != S_FALSE)
    }

    fn first(&self) -> Option<PathBuf> {
        self.chosen.borrow().first().cloned()
    }

    fn all(&self) -> Option<Result<IShellItemArray>> {
        let paths = self.chosen.borrow().clone();
        (!paths.is_empty()).then(|| unsafe {
            let lists = paths.iter().map(|path| List::new(path)).collect::<Result<Vec<_>>>()?;
            let raw: Vec<*const ITEMIDLIST> = lists.iter().map(|list| list.0 as *const _).collect();
            SHCreateShellItemArrayFromIDLists(&raw)
        })
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

struct List(*mut ITEMIDLIST);

impl List {
    fn new(path: &Path) -> Result<Self> {
        let (path, mut list) = (HSTRING::from(path.as_os_str()), std::ptr::null_mut());
        unsafe {
            if SHParseDisplayName(&path, None, &mut list, 0, None).is_err() {
                // The file is not there yet, which is normal when saving.
                list = SHSimpleIDListFromPath(&path);
            }
        }
        if list.is_null() { Err(E_FAIL.into()) } else { Ok(Self(list)) }
    }

    fn item(&self) -> Result<IShellItem> {
        unsafe { SHCreateItemFromIDList(self.0) }
    }
}

impl Drop for List {
    fn drop(&mut self) {
        unsafe { ILFree(Some(self.0)) };
    }
}

unsafe fn path_of(item: Option<&IShellItem>) -> Option<PathBuf> {
    let text = item?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let path = text.to_string().ok().map(PathBuf::from);
    CoTaskMemFree(Some(text.0 as *const _));
    path
}

fn text(from: &PCWSTR) -> String {
    if from.is_null() { String::new() } else { unsafe { from.to_string() }.unwrap_or_default() }
}

/// Methods that only Windows' version needs to know about.
macro_rules! pass_on {
    ($to:ident: $($name:ident($($value:ident: $kind:ty),*) $(-> $result:ty)?;)*) => {
        $(fn $name(&self $(, $value: $kind)*) -> Result<pass_on!(@ $($result)?)> {
            unsafe { self.$to()?.$name($($value.hand_on()),*) }
        })*
    };
    (@) => { () };
    (@ $result:ty) => { $result };
}

/// Turns a value as it arrives into the form in which it is given away.
trait HandOn {
    type Out<'a>
    where
        Self: 'a;

    fn hand_on(&self) -> Self::Out<'_>;
}

macro_rules! as_it_is {
    ($($kind:ty),*) => { $(impl HandOn for $kind { type Out<'a> = Self; fn hand_on(&self) -> Self { *self } })* };
}

as_it_is!(u32, HRESULT, FILEOPENDIALOGOPTIONS, FDAP, CDCONTROLSTATEF, HWND, *const GUID);

impl HandOn for &PCWSTR {
    type Out<'a> = PCWSTR where Self: 'a;

    fn hand_on(&self) -> PCWSTR {
        **self
    }
}

impl HandOn for BOOL {
    type Out<'a> = bool;

    fn hand_on(&self) -> bool {
        self.as_bool()
    }
}

impl<T: Interface> HandOn for Ref<'_, T> {
    type Out<'a> = Option<&'a T> where Self: 'a;

    fn hand_on(&self) -> Option<&T> {
        self.as_ref()
    }
}

macro_rules! dialog {
    ($kind:ident, $own:ident) => {
        impl $kind {
            fn windows(&self) -> Result<&IFileDialog> {
                Ok(&self.0.windows)
            }

            fn newer(&self) -> Result<IFileDialog2> {
                self.0.windows.cast()
            }

            fn own(&self) -> Result<$own> {
                self.0.windows.cast()
            }

            fn controls(&self) -> Result<IFileDialogCustomize> {
                self.0.custom.set(true);
                self.0.windows.cast()
            }
        }

        impl IModalWindow_Impl for concat_impl!($kind) {
            fn Show(&self, owner: HWND) -> Result<()> {
                let me: $own = self.to_interface();
                self.0.show(owner, &me.cast()?)
            }
        }

        impl IFileDialog_Impl for concat_impl!($kind) {
            fn SetFileTypes(&self, count: u32, types: *const COMDLG_FILTERSPEC) -> Result<()> {
                if types.is_null() {
                    return Err(E_INVALIDARG.into());
                }
                let types = unsafe { std::slice::from_raw_parts(types, count as usize) };
                self.0.asked.borrow_mut().types = types.iter().map(|t| (text(&t.pszName), text(&t.pszSpec))).collect();
                unsafe { self.0.windows.SetFileTypes(types) }
            }

            fn SetFileTypeIndex(&self, kind: u32) -> Result<()> {
                self.0.kind.set(kind);
                unsafe { self.0.windows.SetFileTypeIndex(kind) }
            }

            fn GetFileTypeIndex(&self) -> Result<u32> {
                if self.0.first().is_some() { Ok(self.0.kind.get()) } else { unsafe { self.0.windows.GetFileTypeIndex() } }
            }

            fn Advise(&self, listener: Ref<IFileDialogEvents>) -> Result<u32> {
                let cookie = unsafe { self.0.windows.Advise(listener.as_ref())? };
                self.0.listeners.borrow_mut().extend(listener.cloned().map(|listener| (cookie, listener)));
                Ok(cookie)
            }

            fn Unadvise(&self, cookie: u32) -> Result<()> {
                let gone: Vec<_> = {
                    let mut listeners = self.0.listeners.borrow_mut();
                    let (gone, rest) = listeners.drain(..).partition(|(number, _)| *number == cookie);
                    *listeners = rest;
                    gone
                };
                drop(gone);
                unsafe { self.0.windows.Unadvise(cookie) }
            }

            fn SetDefaultFolder(&self, folder: Ref<IShellItem>) -> Result<()> {
                self.0.asked.borrow_mut().usual = unsafe { path_of(folder.as_ref()) };
                unsafe { self.0.windows.SetDefaultFolder(folder.as_ref()) }
            }

            fn SetFolder(&self, folder: Ref<IShellItem>) -> Result<()> {
                self.0.asked.borrow_mut().folder = unsafe { path_of(folder.as_ref()) };
                unsafe { self.0.windows.SetFolder(folder.as_ref()) }
            }

            fn GetFolder(&self) -> Result<IShellItem> {
                match self.0.first().as_ref().and_then(|path| path.parent()) {
                    Some(folder) => List::new(folder)?.item(),
                    None => unsafe { self.0.windows.GetFolder() },
                }
            }

            fn GetCurrentSelection(&self) -> Result<IShellItem> {
                match self.0.first() {
                    Some(path) => List::new(&path)?.item(),
                    None => unsafe { self.0.windows.GetCurrentSelection() },
                }
            }

            fn SetFileName(&self, name: &PCWSTR) -> Result<()> {
                self.0.asked.borrow_mut().name = text(name);
                unsafe { self.0.windows.SetFileName(*name) }
            }

            fn GetFileName(&self) -> Result<PWSTR> {
                match self.0.first() {
                    Some(path) => unsafe { SHStrDupW(&HSTRING::from(name_of(&path))) },
                    None => unsafe { self.0.windows.GetFileName() },
                }
            }

            fn SetTitle(&self, title: &PCWSTR) -> Result<()> {
                self.0.asked.borrow_mut().title = text(title);
                unsafe { self.0.windows.SetTitle(*title) }
            }

            fn SetOkButtonLabel(&self, label: &PCWSTR) -> Result<()> {
                self.0.asked.borrow_mut().button = text(label);
                unsafe { self.0.windows.SetOkButtonLabel(*label) }
            }

            fn SetDefaultExtension(&self, ending: &PCWSTR) -> Result<()> {
                self.0.asked.borrow_mut().ending = Some(text(ending));
                unsafe { self.0.windows.SetDefaultExtension(*ending) }
            }

            fn GetResult(&self) -> Result<IShellItem> {
                match self.0.first() {
                    Some(path) => List::new(&path)?.item(),
                    None => unsafe { self.0.windows.GetResult() },
                }
            }

            pass_on! { windows:
                SetOptions(options: FILEOPENDIALOGOPTIONS);
                GetOptions() -> FILEOPENDIALOGOPTIONS;
                SetFileNameLabel(label: &PCWSTR);
                AddPlace(place: Ref<IShellItem>, at: FDAP);
                Close(result: HRESULT);
                SetClientGuid(id: *const GUID);
                ClearClientData();
                SetFilter(filter: Ref<IShellItemFilter>);
            }
        }

        impl IFileDialog2_Impl for concat_impl!($kind) {
            pass_on! { newer:
                SetCancelButtonLabel(label: &PCWSTR);
                SetNavigationRoot(root: Ref<IShellItem>);
            }
        }

        impl IFileDialogCustomize_Impl for concat_impl!($kind) {
            pass_on! { controls:
                EnableOpenDropDown(control: u32);
                AddMenu(control: u32, label: &PCWSTR);
                AddPushButton(control: u32, label: &PCWSTR);
                AddComboBox(control: u32);
                AddRadioButtonList(control: u32);
                AddCheckButton(control: u32, label: &PCWSTR, on: BOOL);
                AddEditBox(control: u32, text: &PCWSTR);
                AddSeparator(control: u32);
                AddText(control: u32, text: &PCWSTR);
                SetControlLabel(control: u32, label: &PCWSTR);
                GetControlState(control: u32) -> CDCONTROLSTATEF;
                SetControlState(control: u32, state: CDCONTROLSTATEF);
                GetEditBoxText(control: u32) -> *mut u16;
                SetEditBoxText(control: u32, text: &PCWSTR);
                GetCheckButtonState(control: u32) -> BOOL;
                SetCheckButtonState(control: u32, on: BOOL);
                AddControlItem(control: u32, item: u32, label: &PCWSTR);
                RemoveControlItem(control: u32, item: u32);
                RemoveAllControlItems(control: u32);
                GetControlItemState(control: u32, item: u32) -> CDCONTROLSTATEF;
                SetControlItemState(control: u32, item: u32, state: CDCONTROLSTATEF);
                GetSelectedControlItem(control: u32) -> u32;
                SetSelectedControlItem(control: u32, item: u32);
                StartVisualGroup(control: u32, label: &PCWSTR);
                EndVisualGroup();
                MakeProminent(control: u32);
                SetControlItemText(control: u32, item: u32, label: &PCWSTR);
            }
        }
    };
}

/// The name under which `implement` expects the methods of an object.
macro_rules! concat_impl {
    (Opener) => { Opener_Impl };
    (Saver) => { Saver_Impl };
    ($kind:ident) => { $kind };
}

dialog!(Opener, IFileOpenDialog);
dialog!(Saver, IFileSaveDialog);

impl IFileOpenDialog_Impl for Opener_Impl {
    fn GetResults(&self) -> Result<IShellItemArray> {
        self.0.all().unwrap_or_else(|| unsafe { self.own()?.GetResults() })
    }

    fn GetSelectedItems(&self) -> Result<IShellItemArray> {
        self.0.all().unwrap_or_else(|| unsafe { self.own()?.GetSelectedItems() })
    }
}

impl IFileSaveDialog_Impl for Saver_Impl {
    fn SetSaveAsItem(&self, item: Ref<IShellItem>) -> Result<()> {
        if let Some(path) = unsafe { path_of(item.as_ref()) } {
            let mut asked = self.0.asked.borrow_mut();
            (asked.folder, asked.name) = (path.parent().map(Path::to_path_buf), name_of(&path));
        }
        unsafe { self.own()?.SetSaveAsItem(item.as_ref()) }
    }

    pass_on! { own:
        SetProperties(store: Ref<IPropertyStore>);
        SetCollectedProperties(list: Ref<IPropertyDescriptionList>, defaults: BOOL);
        GetProperties() -> IPropertyStore;
        ApplyProperties(item: Ref<IShellItem>, store: Ref<IPropertyStore>, owner: HWND, sink: Ref<IFileOperationProgressSink>);
    }
}
