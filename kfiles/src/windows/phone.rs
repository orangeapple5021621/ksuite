//! Phones, cameras and players. They are no drives: Windows hands out what is on them piece by piece.

use crate::folder::{date_of, Entry};
use crate::native::shell::{self, known_folder, say};
use crate::progress::Progress;
use crate::work::aside;
use crate::{archive, plan};
use kit::{Dialog, Sprite, Win};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Devices::PortableDevices::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, SECURITY_IMPERSONATION};
use windows::Win32::System::Com::*;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};
use windows::Win32::System::Variant::{VT_DATE, VT_LPWSTR};
use windows::Win32::UI::Shell::{FOLDERID_Downloads, FOLDERID_Pictures, SHStrDupW};

/// Stands in front of every path on one of them: `phone:\My phone\Internal storage\DCIM`.
const TOP: &str = "phone:";
/// What Windows calls a device itself.
const ITSELF: &str = "DEVICE";
/// Sticks and memory cards are listed here, too, but those are drives.
const DRIVES: &str = "wpdbusenum";
/// How often the files that were found so far are shown. Reading thousands of them takes a while.
const SHOW: Duration = Duration::from_millis(400);
const PIECE: usize = 256 * 1024;
const LARGEST_PREVIEW: usize = 4 << 20;
const MEDIA: [&str; 16] = ["jpg", "jpeg", "png", "gif", "heic", "heif", "dng", "webp", "avif", "raw", "mp4", "mov", "3gp", "mkv", "avi", "webm"];

/// What happens to a file whose name is taken.
#[derive(Clone, Copy, PartialEq)]
pub enum Meets {
    /// It gets a number.
    Number,
    /// It stays away, if it is the same one.
    Known,
    Replaces,
}

#[derive(Clone)]
struct Item {
    id: String,
    is_folder: bool,
    size: u64,
    modified: u64,
}

struct Device {
    name: String,
    id: HSTRING,
    content: IPortableDeviceContent,
    properties: IPortableDeviceProperties,
    resources: IPortableDeviceResources,
    keys: IPortableDeviceKeyCollection,
    known: Mutex<HashMap<PathBuf, Item>>,
}

// Made by the class that Windows has for use on any thread.
unsafe impl Send for Device {}
unsafe impl Sync for Device {}

static SEEN: Mutex<Vec<(String, HSTRING)>> = Mutex::new(Vec::new());
static OPEN: Mutex<Vec<Arc<Device>>> = Mutex::new(Vec::new());

pub fn is(path: &Path) -> bool {
    path.starts_with(TOP)
}

/// Whether files can be put there, as opposed to where the storages are listed.
pub fn takes_files(path: &Path) -> bool {
    is(path) && path.components().count() > 2
}

pub fn names() -> Vec<(String, PathBuf)> {
    SEEN.lock().unwrap().iter().map(|(name, _)| (name.clone(), Path::new(TOP).join(name))).collect()
}

/// Looks for those that are connected.
pub fn look() {
    let found = connected().unwrap_or_default();
    OPEN.lock().unwrap().retain(|device| found.iter().any(|(name, id)| *name == device.name && *id == device.id));
    *SEEN.lock().unwrap() = found;
}

fn connected() -> windows::core::Result<Vec<(String, HSTRING)>> {
    static STAYS: Once = Once::new();
    // The devices are kept open from one thread to the next.
    STAYS.call_once(|| _ = unsafe { CoIncrementMTAUsage() });
    unsafe {
        let manager: IPortableDeviceManager = CoCreateInstance(&PortableDeviceManager, None, CLSCTX_INPROC_SERVER)?;
        let mut count = 0;
        manager.GetDevices(std::ptr::null_mut(), &mut count)?;
        let mut ids = vec![PWSTR::null(); count as usize];
        manager.GetDevices(ids.as_mut_ptr(), &mut count)?;
        let mut all: Vec<(String, HSTRING)> = Vec::new();
        for id in ids.into_iter().take(count as usize).map(|id| taken(id)) {
            if id.to_lowercase().contains(DRIVES) && !cfg!(any(test, feature = "rehearse")) {
                continue;
            }
            let id = HSTRING::from(id);
            let own = named(|name, long| manager.GetDeviceFriendlyName(&id, name, long)).or_else(|| named(|name, long| manager.GetDeviceDescription(&id, name, long)));
            let own = clean(&own.unwrap_or("Phone".into()));
            let name = (1..).map(|i| if i == 1 { own.clone() } else { format!("{own} ({i})") }).find(|name| !all.iter().any(|(other, _)| other == name)).unwrap();
            all.push((name, id));
        }
        Ok(all)
    }
}

fn named(ask: impl Fn(PWSTR, *mut u32) -> windows::core::Result<()>) -> Option<String> {
    let mut long = 0;
    let _ = ask(PWSTR::null(), &mut long);
    let mut name = vec![0u16; long as usize + 1];
    ask(PWSTR(name.as_mut_ptr()), &mut long).ok()?;
    Some(String::from_utf16_lossy(&name).trim_end_matches('\0').trim().to_string()).filter(|name| !name.is_empty())
}

unsafe fn taken(text: PWSTR) -> String {
    let words = text.to_string().unwrap_or_default();
    CoTaskMemFree(Some(text.0.cast()));
    words
}

/// A name that Windows can take for a file. Phones allow more.
fn clean(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let name = name.trim_end_matches([' ', '.']);
    if name.is_empty() { "_".into() } else { name.into() }
}

fn trouble(error: windows::core::Error) -> Error {
    let code = error.code();
    let is = |errors: &[WIN32_ERROR]| errors.iter().any(|error| error.to_hresult() == code);
    if is(&[ERROR_DEVICE_NOT_CONNECTED, ERROR_GEN_FAILURE, ERROR_SEM_TIMEOUT, ERROR_BAD_COMMAND]) {
        Error::other("It does not answer. Is it still connected and unlocked?")
    } else if is(&[ERROR_BUSY, ERROR_NOT_READY]) {
        Error::other("It is busy. Is it unlocked?")
    } else if is(&[ERROR_ACCESS_DENIED, ERROR_NOT_SUPPORTED, ERROR_WRITE_PROTECT]) || code == E_NOTIMPL {
        Error::other("The device does not allow that")
    } else if is(&[ERROR_DISK_FULL]) {
        Error::other("There is no room left on it")
    } else if is(&[ERROR_NOT_FOUND, ERROR_FILE_NOT_FOUND]) {
        ErrorKind::NotFound.into()
    } else {
        Error::other(error.message())
    }
}

/// What the device is called that a path leads to.
fn name_of(path: &Path) -> String {
    path.components().nth(1).map(|name| name.as_os_str().to_string_lossy().into_owned()).unwrap_or_default()
}

fn device(path: &Path) -> Result<Arc<Device>> {
    let gone = || Error::other("It is not connected any more");
    let name = name_of(path);
    if let Some(open) = OPEN.lock().unwrap().iter().find(|device| device.name == name) {
        return Ok(open.clone());
    }
    let find = || SEEN.lock().unwrap().iter().find(|(other, _)| *other == name).map(|(_, id)| id.clone());
    let id = find().or_else(|| {
        look();
        find()
    });
    let device = Arc::new(Device::open(name, id.ok_or_else(gone)?).map_err(trouble)?);
    OPEN.lock().unwrap().push(device.clone());
    Ok(device)
}

fn values() -> windows::core::Result<IPortableDeviceValues> {
    unsafe { CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER) }
}

impl Device {
    fn open(name: String, id: HSTRING) -> windows::core::Result<Self> {
        unsafe {
            let device: IPortableDevice = CoCreateInstance(&PortableDeviceFTM, None, CLSCTX_INPROC_SERVER)?;
            let about = values()?;
            about.SetStringValue(&WPD_CLIENT_NAME, w!("Files"))?;
            about.SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 1)?;
            about.SetUnsignedIntegerValue(&WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE, SECURITY_IMPERSONATION.0)?;
            if device.Open(&id, &about).is_err() {
                about.SetUnsignedIntegerValue(&WPD_CLIENT_DESIRED_ACCESS, GENERIC_READ.0)?;
                device.Open(&id, &about)?;
            }
            let content = device.Content()?;
            let keys: IPortableDeviceKeyCollection = CoCreateInstance(&PortableDeviceKeyCollection, None, CLSCTX_INPROC_SERVER)?;
            for key in [WPD_OBJECT_NAME, WPD_OBJECT_ORIGINAL_FILE_NAME, WPD_OBJECT_CONTENT_TYPE, WPD_FUNCTIONAL_OBJECT_CATEGORY, WPD_OBJECT_SIZE, WPD_OBJECT_DATE_MODIFIED, WPD_OBJECT_DATE_CREATED, WPD_OBJECT_ISHIDDEN] {
                keys.Add(&key)?;
            }
            Ok(Self { name, id, properties: content.Properties()?, resources: content.Transfer()?, content, keys, known: Mutex::default() })
        }
    }

    fn children(&self, id: &str) -> windows::core::Result<Vec<String>> {
        let mut all = Vec::new();
        unsafe {
            let list = self.content.EnumObjects(0, &HSTRING::from(id), None)?;
            loop {
                let (mut next, mut count) = ([PWSTR::null(); 64], 0);
                let result = list.Next(&mut next, &mut count);
                all.extend(next.iter().take(count as usize).map(|id| taken(*id)));
                result.ok()?;
                if result != S_OK {
                    return Ok(all);
                }
            }
        }
    }

    /// None for what is neither a file nor a folder.
    fn about(&self, id: String) -> Option<(String, bool, Item)> {
        unsafe {
            let about = self.properties.GetValues(&HSTRING::from(&id), &self.keys).ok()?;
            let text = |key| Some(taken(about.GetStringValue(key).ok()?)).filter(|text| !text.is_empty());
            let kind = about.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE).unwrap_or_default();
            let is_storage = kind == WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT;
            if is_storage && about.GetGuidValue(&WPD_FUNCTIONAL_OBJECT_CATEGORY).is_ok_and(|kind| kind != WPD_FUNCTIONAL_CATEGORY_STORAGE) {
                return None;
            }
            let file = text(&WPD_OBJECT_ORIGINAL_FILE_NAME).filter(|_| !is_storage);
            let modified = [WPD_OBJECT_DATE_MODIFIED, WPD_OBJECT_DATE_CREATED].iter().find_map(|key| date(&about.GetValue(key).ok()?)).unwrap_or(0);
            let is_folder = is_storage || kind == WPD_CONTENT_TYPE_FOLDER;
            let size = if is_folder { 0 } else { about.GetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE).unwrap_or(0) };
            let is_hidden = about.GetBoolValue(&WPD_OBJECT_ISHIDDEN).is_ok_and(|is| is.as_bool());
            Some((clean(&file.or_else(|| text(&WPD_OBJECT_NAME))?), is_hidden, Item { id, is_folder, size, modified }))
        }
    }

    /// `tell` gets what there is so far now and then, and returns false once nobody wants to know.
    fn read(&self, folder: &Path, tell: &mut dyn FnMut(&[Entry]) -> bool) -> Result<Vec<Entry>> {
        let ids = self.children(&self.item(folder)?.id).map_err(trouble)?;
        let (mut all, mut last) = (Vec::<Entry>::new(), Instant::now());
        let mut names: HashMap<String, u32> = HashMap::new();
        for (name, is_hidden, item) in ids.into_iter().filter_map(|id| self.about(id)) {
            // Two files on a phone may differ in nothing but large letters.
            let count = names.entry(name.to_lowercase()).and_modify(|count| *count += 1).or_insert(1);
            let name = if *count == 1 { name } else { format!("{count} {name}") };
            let path = folder.join(&name);
            let attributes = if is_hidden || name.starts_with('.') { FILE_ATTRIBUTE_HIDDEN.0 } else { 0 };
            all.push(Entry { name, path: path.clone(), folder: item.is_folder, size: item.size, modified: item.modified, attributes, within: None });
            self.known.lock().unwrap().insert(path, item);
            if last.elapsed() > SHOW {
                if !tell(&all) {
                    return Err(ErrorKind::Interrupted.into());
                }
                last = Instant::now();
            }
        }
        Ok(all)
    }

    fn item(&self, path: &Path) -> Result<Item> {
        if path.components().count() <= 2 {
            return Ok(Item { id: ITSELF.into(), is_folder: true, size: 0, modified: 0 });
        }
        let known = || self.known.lock().unwrap().get(path).cloned();
        if let Some(item) = known() {
            return Ok(item);
        }
        self.read(path.parent().ok_or(ErrorKind::NotFound)?, &mut |_| true)?;
        known().ok_or(ErrorKind::NotFound.into())
    }

    fn forget(&self, path: &Path) {
        self.known.lock().unwrap().retain(|known, _| !known.starts_with(path));
    }

    fn stream(&self, id: &str, what: &PROPERTYKEY) -> windows::core::Result<(IStream, usize)> {
        let (mut stream, mut best) = (None, 0);
        unsafe { self.resources.GetStream(&HSTRING::from(id), what, STGM_READ.0, &mut best, &mut stream) }?;
        Ok((stream.ok_or(E_FAIL)?, (best as usize).clamp(PIECE, 4 << 20)))
    }

    /// Everything that has to come for these, each with where it goes. Folders come before what is in them.
    fn gather(&self, path: &Path, to: PathBuf, all: &mut Vec<(Item, PathBuf)>) -> Result<()> {
        let item = self.item(path)?;
        let is_folder = item.is_folder;
        all.push((item, to.clone()));
        if is_folder {
            for entry in self.read(path, &mut |_| true)? {
                self.gather(&entry.path, to.join(&entry.name), all)?;
            }
        }
        Ok(())
    }

    fn fetch(&self, item: &Item, to: &Path, progress: &Progress) -> Result<()> {
        let (stream, piece) = self.stream(&item.id, &WPD_RESOURCE_DEFAULT).map_err(trouble)?;
        let mut file = File::create(to)?;
        let result = pour(&stream, piece, |bytes| {
            file.write_all(bytes)?;
            Ok(progress.add(bytes.len() as u64))
        });
        if result.is_err() {
            let _ = stream.cast::<IPortableDeviceDataStream>().map(|stream| unsafe { stream.Cancel() });
            drop(file);
            let _ = std::fs::remove_file(to);
            return result;
        }
        // Whoever sorts pictures by date wants the day they were taken.
        if let Some(date) = date_of(item.modified) {
            let _ = file.set_modified(date);
        }
        Ok(())
    }

    /// Makes something new on the device, which gets its bytes through the stream.
    unsafe fn describe(&self, parent: &str, name: &str, kind: &GUID) -> windows::core::Result<IPortableDeviceValues> {
        let about = values()?;
        let name = HSTRING::from(name);
        about.SetStringValue(&WPD_OBJECT_PARENT_ID, &HSTRING::from(parent))?;
        about.SetStringValue(&WPD_OBJECT_NAME, &name)?;
        about.SetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME, &name)?;
        about.SetGuidValue(&WPD_OBJECT_CONTENT_TYPE, kind)?;
        Ok(about)
    }

    fn make_folder(&self, parent: &str, name: &str) -> windows::core::Result<String> {
        let mut id = PWSTR::null();
        unsafe {
            self.content.CreateObjectWithPropertiesOnly(&self.describe(parent, name, &WPD_CONTENT_TYPE_FOLDER)?, &mut id)?;
            Ok(taken(id))
        }
    }

    fn put(&self, file: &Path, parent: &str, name: &str, progress: &Progress) -> Result<()> {
        let mut from = File::open(file)?;
        let size = from.metadata()?.len();
        let (mut stream, mut best) = (None, 0);
        unsafe {
            let about = self.describe(parent, name, &WPD_CONTENT_TYPE_GENERIC_FILE).map_err(trouble)?;
            about.SetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE, size).map_err(trouble)?;
            about.SetGuidValue(&WPD_OBJECT_FORMAT, &WPD_OBJECT_FORMAT_UNSPECIFIED).map_err(trouble)?;
            self.content.CreateObjectWithPropertiesAndData(&about, &mut stream, &mut best, std::ptr::null_mut()).map_err(trouble)?;
        }
        let stream = stream.ok_or(ErrorKind::Other)?;
        let mut bytes = vec![0; (best as usize).clamp(PIECE, 4 << 20)];
        loop {
            let count = from.read(&mut bytes)?;
            if count == 0 {
                return unsafe { stream.Commit(STGC_DEFAULT) }.map_err(trouble);
            }
            let mut rest = &bytes[..count];
            while !rest.is_empty() {
                let mut written = 0;
                unsafe { stream.Write(rest.as_ptr().cast(), rest.len() as u32, Some(&mut written)) }.ok().map_err(trouble)?;
                rest = &rest[(written as usize).min(rest.len())..];
            }
            if !progress.add(count as u64) {
                let _ = stream.cast::<IPortableDeviceDataStream>().map(|stream| unsafe { stream.Cancel() });
                return Err(ErrorKind::Interrupted.into());
            }
        }
    }
}

fn pour(from: &IStream, piece: usize, mut take: impl FnMut(&[u8]) -> Result<bool>) -> Result<()> {
    let mut bytes = vec![0u8; piece];
    loop {
        let mut count = 0;
        unsafe { from.Read(bytes.as_mut_ptr().cast(), piece as u32, Some(&mut count)) }.ok().map_err(trouble)?;
        if count == 0 {
            return Ok(());
        }
        if !take(&bytes[..count as usize])? {
            return Err(ErrorKind::Interrupted.into());
        }
    }
}

/// Turns the time of where this PC is into that of everywhere.
pub fn from_here(ticks: u64) -> Option<u64> {
    let ticks = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut here, mut there, mut moment) = Default::default();
    unsafe {
        FileTimeToSystemTime(&ticks, &mut here).ok()?;
        TzSpecificLocalTimeToSystemTime(None, &here, &mut there).ok()?;
        SystemTimeToFileTime(&there, &mut moment).ok()?;
    }
    Some((moment.dwHighDateTime as u64) << 32 | moment.dwLowDateTime as u64)
}

/// Phones tell the time of where they are, in days since the end of 1899.
fn date(value: &PROPVARIANT) -> Option<u64> {
    const FIRST: f64 = 109_205.0;
    let value = unsafe { &value.Anonymous.Anonymous };
    let days = (value.vt == VT_DATE).then(|| unsafe { value.Anonymous.date })?;
    from_here(((days + FIRST).max(0.0) * 864e9) as u64)
}

pub fn read(folder: &Path, tell: &mut dyn FnMut(&[Entry]) -> bool) -> Result<Vec<Entry>> {
    if folder.as_os_str() == TOP {
        look();
        return Ok(names().into_iter().map(|(name, path)| Entry { name, path, folder: true, size: 0, modified: 0, attributes: 0, within: None }).collect());
    }
    let device = device(folder)?;
    let all = device.read(folder, tell);
    if let Err(error) = &all {
        // It may be back the next time, but not as this one.
        if error.kind() != ErrorKind::Interrupted {
            OPEN.lock().unwrap().retain(|open| !Arc::ptr_eq(open, &device));
        }
    }
    let all = all?;
    if all.is_empty() && !takes_files(folder) {
        return Err(Error::other("Unlock it, and allow this PC there to see its files"));
    }
    Ok(all)
}

/// The small picture that the device keeps of a file.
pub fn preview(path: &Path, size: i32) -> Option<Sprite> {
    let device = device(path).ok()?;
    let (stream, piece) = device.stream(&device.item(path).ok()?.id, &WPD_RESOURCE_THUMBNAIL).ok()?;
    let mut bytes = Vec::new();
    pour(&stream, piece, |more| {
        bytes.extend(more);
        Ok(bytes.len() < LARGEST_PREVIEW)
    }).ok()?;
    unsafe { painted(&bytes, size as u32) }.ok()
}

unsafe fn painted(bytes: &[u8], size: u32) -> windows::core::Result<Sprite> {
    let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let stream = tools.CreateStream()?;
    stream.InitializeFromMemory(bytes)?;
    let frame = tools.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
    let (mut wide, mut high) = (0, 0);
    frame.GetSize(&mut wide, &mut high)?;
    let long = wide.max(high).max(1);
    let (wide, high) = ((wide * size / long).max(1), (high * size / long).max(1));
    let scaler = tools.CreateBitmapScaler()?;
    scaler.Initialize(&frame, wide, high, WICBitmapInterpolationModeFant)?;
    let picture = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &scaler)?;
    let mut px = vec![0u32; (wide * high) as usize];
    picture.CopyPixels(std::ptr::null(), wide * 4, std::slice::from_raw_parts_mut(px.as_mut_ptr().cast(), px.len() * 4))?;
    let mut whole = vec![0u32; (size * size) as usize];
    let (x, y) = ((size - wide) / 2, (size - high) / 2);
    for (row, line) in px.chunks(wide as usize).enumerate() {
        let at = ((y as usize + row) * size as usize) + x as usize;
        whole[at..at + line.len()].copy_from_slice(line);
    }
    Ok(Sprite::new(size as usize, whole))
}

/// Copies files and folders from a device into a folder. Returns those that came, or None if it was stopped.
pub fn fetch(paths: &[PathBuf], to: &Path, meets: Meets) -> Option<Vec<PathBuf>> {
    let progress = Progress::start(format!("Copying from {}", paths.first().map(|path| name_of(path)).unwrap_or_default()));
    let (mut all, mut tops) = (Vec::new(), Vec::new());
    let gathered = paths.iter().try_for_each(|path| {
        let device = device(path)?;
        let wanted = to.join(path.file_name().unwrap_or_default());
        let ending = wanted.extension().map(|ending| ending.to_string_lossy().into_owned()).unwrap_or_default();
        let place = if meets == Meets::Number { plan::free(&wanted, &ending, &tops) } else { wanted };
        let mut own = Vec::new();
        device.gather(path, place.clone(), &mut own)?;
        tops.push(place);
        all.extend(own.into_iter().map(|(item, to)| (device.clone(), item, to)));
        Ok(())
    });
    if meets == Meets::Known {
        all.retain(|(_, item, to)| item.is_folder || !to.metadata().is_ok_and(|there| there.len() == item.size));
    }
    let result = gathered.and_then(|()| {
        progress.expect(all.iter().map(|(_, item, _)| item.size).sum());
        all.iter().try_for_each(|(device, item, to)| {
            if item.is_folder {
                return if to.is_dir() { Ok(()) } else { std::fs::create_dir_all(to) };
            }
            progress.name(&to.file_name().unwrap_or_default().to_string_lossy());
            let ending = to.extension().map(|ending| ending.to_string_lossy().into_owned()).unwrap_or_default();
            let to = if meets == Meets::Known && to.exists() { plan::free(to, &ending, &[]) } else { to.clone() };
            device.fetch(item, &to, &progress)
        })
    });
    progress.end();
    finish(result, "Not everything was copied").then_some(tops)
}

/// Tells what went wrong, unless it was the user who stopped it.
fn finish(result: Result<()>, title: &str) -> bool {
    if let Err(error) = &result {
        if error.kind() != ErrorKind::Interrupted {
            say(title, &error.to_string());
        }
    }
    result.is_ok()
}

/// Brings what is not here yet into a folder of its own, and returns that.
pub fn bring_over(paths: &[PathBuf]) -> Option<PathBuf> {
    let name = name_of(paths.first()?);
    let is_media = |path: &PathBuf| path.extension().is_none_or(|ending| MEDIA.iter().any(|known| ending.eq_ignore_ascii_case(known)));
    let home = known_folder(if paths.iter().any(is_media) { &FOLDERID_Pictures } else { &FOLDERID_Downloads })?;
    let folder = home.join(format!("From {name}"));
    std::fs::create_dir_all(&folder).ok()?;
    fetch(paths, &folder, Meets::Known).map(|_| folder)
}

/// Opens a file with its program. What is changed in it does not come back.
pub fn open(win: Win, path: PathBuf) {
    let window = win.hwnd.0 as isize;
    aside(move || {
        let Ok(folder) = archive::aside(Path::new("From a phone")) else { return };
        if let Some(file) = fetch(&[path], &folder, Meets::Number).and_then(|files| files.into_iter().next()) {
            shell::open(Win { hwnd: HWND(window as *mut _) }, &file);
        }
    });
}

/// Copies files of this PC into a folder on a device.
pub fn put(files: &[PathBuf], to: &Path) {
    let progress = Progress::start(format!("Copying to {}", name_of(to)));
    let result = device(to).and_then(|device| {
        let there: Vec<String> = device.read(to, &mut |_| true)?.into_iter().map(|entry| entry.name.to_lowercase()).collect();
        progress.expect(files.iter().map(|file| size_of(file)).sum());
        let parent = device.item(to)?.id;
        files.iter().try_for_each(|file| send(&device, file, &parent, &there, &progress))
    });
    progress.end();
    finish(result, "Not everything was copied");
}

fn size_of(path: &Path) -> u64 {
    match std::fs::read_dir(path) {
        Ok(inside) => inside.flatten().map(|entry| size_of(&entry.path())).sum(),
        Err(_) => path.metadata().map_or(0, |about| about.len()),
    }
}

fn send(device: &Device, file: &Path, parent: &str, there: &[String], progress: &Progress) -> Result<()> {
    let (stem, ending) = (file.file_stem().unwrap_or_default().to_string_lossy(), file.extension().map(|ending| format!(".{}", ending.to_string_lossy())).unwrap_or_default());
    let name = (1..).map(|i| if i == 1 { format!("{stem}{ending}") } else { format!("{stem} ({i}){ending}") }).find(|name| !there.contains(&name.to_lowercase())).unwrap();
    progress.name(&name);
    if !file.is_dir() {
        return device.put(file, parent, &name, progress);
    }
    let folder = device.make_folder(parent, &name).map_err(trouble)?;
    std::fs::read_dir(file)?.flatten().try_for_each(|entry| send(device, &entry.path(), &folder, &[], progress))
}

pub fn delete(paths: &[PathBuf]) -> bool {
    let what = match paths {
        [] => return false,
        [one] => format!("\u{201C}{}\u{201D}", one.file_name().unwrap_or_default().to_string_lossy()),
        all => format!("{} items", all.len()),
    };
    let answer = Dialog::new(format!("Delete {what}?"), "It has no Recycle Bin, so this is gone for good.").buttons(&["Delete", "Cancel"]).warns().ask(None);
    if answer.button != 0 {
        return false;
    }
    let result = device(&paths[0]).and_then(|device| {
        let ids = paths.iter().map(|path| Ok(device.item(path)?.id)).collect::<Result<Vec<String>>>()?;
        unsafe {
            let list: IPortableDevicePropVariantCollection = CoCreateInstance(&PortableDevicePropVariantCollection, None, CLSCTX_INPROC_SERVER).map_err(trouble)?;
            for id in ids {
                list.Add(&worded(&id).map_err(trouble)?).map_err(trouble)?;
            }
            let result = device.content.Delete(PORTABLE_DEVICE_DELETE_WITH_RECURSION.0 as u32, &list, std::ptr::null_mut());
            paths.iter().for_each(|path| device.forget(path));
            result.map_err(trouble)
        }
    });
    finish(result, "Not everything was deleted")
}

/// Windows' own way of making one of these gives a kind of text that devices refuse.
unsafe fn worded(text: &str) -> windows::core::Result<PROPVARIANT> {
    let text = PROPVARIANT_0_0_0 { pwszVal: SHStrDupW(&HSTRING::from(text))? };
    let value = PROPVARIANT_0_0 { vt: VT_LPWSTR, Anonymous: text, ..Default::default() };
    Ok(PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: ManuallyDrop::new(value) } })
}

pub fn rename(path: &Path, name: &str) {
    let result = device(path).and_then(|device| {
        let item = device.item(path)?;
        let name = HSTRING::from(name);
        let set = |key: &PROPERTYKEY| unsafe {
            let about = values()?;
            about.SetStringValue(key, &name)?;
            said(&device.properties.SetValues(&HSTRING::from(&item.id), &about)?, key)
        };
        // Most only know one of them.
        let result = set(&WPD_OBJECT_ORIGINAL_FILE_NAME).or_else(|_| set(&WPD_OBJECT_NAME));
        device.forget(path);
        result.map_err(trouble)
    });
    finish(result, "It keeps its name");
}

/// What a device answers about one value that was to be changed.
fn said(results: &IPortableDeviceValues, key: &PROPERTYKEY) -> windows::core::Result<()> {
    unsafe { results.GetErrorValue(key) }.map_or(Ok(()), |result| result.ok())
}

pub fn new_folder(within: &Path) -> Result<PathBuf> {
    let device = device(within)?;
    let there: Vec<String> = device.read(within, &mut |_| true)?.into_iter().map(|entry| entry.name.to_lowercase()).collect();
    let name = (1..).map(|i| if i == 1 { "New folder".into() } else { format!("New folder {i}") }).find(|name: &String| !there.contains(&name.to_lowercase())).unwrap();
    device.make_folder(&device.item(within)?.id, &name).map_err(trouble)?;
    Ok(within.join(name))
}

fn kind_of_copy() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("K Suite files on a phone")) }
}

pub fn has_copied() -> bool {
    unsafe { IsClipboardFormatAvailable(kind_of_copy()) }.is_ok()
}

/// Keeps where they are. They only come once somebody pastes them.
pub fn copy(win: Win, paths: &[PathBuf]) {
    let lines = paths.iter().map(|path| path.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n") + "\0";
    unsafe {
        if OpenClipboard(Some(win.hwnd)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, lines.len()) {
            std::ptr::copy_nonoverlapping(lines.as_ptr(), GlobalLock(memory).cast(), lines.len());
            let _ = GlobalUnlock(memory);
            let _ = SetClipboardData(kind_of_copy(), Some(HANDLE(memory.0)));
        }
        let _ = CloseClipboard();
    }
}

pub fn copied(win: Win) -> Option<Vec<PathBuf>> {
    unsafe {
        OpenClipboard(Some(win.hwnd)).ok()?;
        let lines = GetClipboardData(kind_of_copy()).ok().map(|data| {
            let memory = HGLOBAL(data.0);
            let bytes = std::slice::from_raw_parts(GlobalLock(memory) as *const u8, GlobalSize(memory));
            let text = String::from_utf8_lossy(bytes.split(|byte| *byte == 0).next().unwrap_or_default()).into_owned();
            let _ = GlobalUnlock(memory);
            text
        });
        let _ = CloseClipboard();
        Some(lines?.lines().map(PathBuf::from).filter(|path| is(path)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_on_a_phone_are_told_apart() {
        let folder = Path::new(r"phone:\My phone\Internal storage\DCIM");
        assert!(is(folder) && takes_files(folder) && takes_files(folder.parent().unwrap()));
        assert!(!takes_files(Path::new(r"phone:\My phone")) && !is(Path::new(r"C:\phone:")));
        assert_eq!((clean("a:b?.jpg"), clean("..."), clean("fine.txt")), ("a_b_.jpg".into(), "_".into(), "fine.txt".into()));
    }

    #[test]
    fn days_become_a_date() {
        let mut value = PROPVARIANT::default();
        unsafe {
            (*value.Anonymous.Anonymous).vt = VT_DATE;
            (*value.Anonymous.Anonymous).Anonymous.date = 45_292.5;
        }
        // Noon of the first day of 2024, wherever this PC is.
        let noon = 133_485_840_000_000_000i64;
        assert!((date(&value).unwrap() as i64 - noon).abs() <= 14 * 36_000_000_000);
        assert_eq!(date(&PROPVARIANT::default()), None);
    }

    /// Windows also lists sticks among the devices, which will do for this.
    #[test]
    #[ignore = "needs an empty stick, and writes to it"]
    fn files_go_there_and_come_back() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        look();
        let all = names();
        eprintln!("{all:?}");
        let storages = read(&all[0].1, &mut |_| true).unwrap();
        eprintln!("{storages:?}");
        let storage = if storages.iter().any(|entry| entry.folder) && storages[0].size == 0 { storages[0].path.clone() } else { all[0].1.clone() };
        let here = std::env::temp_dir().join(format!("ksuite phone {}", std::process::id()));
        std::fs::create_dir_all(here.join("trip")).unwrap();
        let bytes: Vec<u8> = (0..700_000u32).map(|i| (i.wrapping_mul(i) >> 7) as u8).collect();
        std::fs::write(here.join("trip").join("a.jpg"), &bytes).unwrap();
        std::fs::write(here.join("b.txt"), "b").unwrap();
        let folder = new_folder(&storage).unwrap();
        put(&[here.join("trip"), here.join("b.txt")], &folder);
        put(&[here.join("b.txt")], &folder);
        let mut there: Vec<(String, u64)> = read(&folder, &mut |_| true).unwrap().into_iter().map(|entry| (entry.name, entry.size)).collect();
        there.sort();
        assert_eq!(there, [("b (2).txt".into(), 1), ("b.txt".into(), 1), ("trip".into(), 0)]);
        rename(&folder.join("b.txt"), "c.txt");
        let back = here.join("back");
        std::fs::create_dir_all(&back).unwrap();
        fetch(&[folder.join("trip"), folder.join("c.txt")], &back, Meets::Number).unwrap();
        assert_eq!((std::fs::read(back.join("trip").join("a.jpg")).unwrap() == bytes, std::fs::read(back.join("c.txt")).unwrap()), (true, b"b".to_vec()));
        fetch(&[folder.join("c.txt")], &back, Meets::Number).unwrap();
        fetch(&[folder.join("c.txt")], &back, Meets::Known).unwrap();
        assert_eq!(std::fs::read_dir(&back).unwrap().count(), 3);
        let _ = std::fs::remove_dir_all(&here);
    }
}
