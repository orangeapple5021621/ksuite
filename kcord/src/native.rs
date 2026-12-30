//! What the window needs from Windows itself.

use crate::call::Taste;
use crate::model::{Presence, Attached, Id};
use kit::registry::{number, set_number, set_text, text, values, USER};
use kit::Win;
use kpick::files::Wish;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Mutex;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

/// A rehearsal keeps away from what belongs to the real program.
const KEY: &str = if cfg!(feature = "rehearse") { r"Software\ksuite\Kcord rehearsal" } else { r"Software\ksuite\Kcord" };

pub fn choose_files(win: Win) -> Vec<PathBuf> {
    let wish = Wish { mode: "many", title: "Send files", near: None, name: "", types: &[("Every file", "*.*")], kind: 0 };
    kit::window::modal(|| wish.ask(win.hwnd))
}

/// Anybody can write a link, so only addresses of pages are opened.
pub fn open_link(address: &str) {
    if ["http://", "https://"].iter().any(|start| address.starts_with(start)) {
        launch(&crate::veil::plain_address(address));
    }
}

#[cfg(not(feature = "rehearse"))]
fn launch(address: &str) {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(address), None, None, SW_SHOWNORMAL) };
}

/// A rehearsal only writes down what it would have opened.
#[cfg(feature = "rehearse")]
fn launch(address: &str) {
    let _ = std::fs::write(kit::settings::folder().join("opened.txt"), address);
}

/// Shows a file in Files.
pub fn show_in_files(path: &Path) {
    let files = kit::sibling("kfiles.exe").unwrap_or("explorer.exe".into());
    let _ = std::process::Command::new(files).arg("--select").arg(path).spawn();
}

pub fn open_folder(path: &Path) {
    let files = kit::sibling("kfiles.exe").unwrap_or("explorer.exe".into());
    let _ = std::process::Command::new(files).arg(path).spawn();
}

/// How a file looks in a message before it has left.
pub fn attached(path: &Path) -> Attached {
    let size = std::fs::metadata(path).map_or(0, |about| about.len());
    let (w, h) = crate::picture::size(path).unwrap_or_default();
    Attached { name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(), small: format!("file:{}", path.display()), size, w, h, ..Default::default() }
}

/// Writes down where Discord's words could not be understood, for whoever repairs it. It says of which kind the
/// next few signs are, but not what they are: letters become `a` and digits `1`.
pub fn note(what: &str, rest: Option<&str>) {
    let shape = |c: char| if c.is_alphabetic() { 'a' } else if c.is_numeric() { '1' } else { c };
    let shape: String = rest.unwrap_or_default().chars().take(40).map(shape).collect();
    let _ = std::fs::write(kit::settings::folder().join("kcord problem.txt"), format!("{what}: {shape}\n"));
}

/// Files that were copied in Files.
pub fn pasted_files() -> Vec<PathBuf> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    const FILES: u32 = 15;
    unsafe {
        if OpenClipboard(None).is_err() {
            return Vec::new();
        }
        let mut files = Vec::new();
        if let Ok(data) = GetClipboardData(FILES) {
            let list = HDROP(data.0);
            for i in 0..DragQueryFileW(list, u32::MAX, None) {
                let mut path = [0u16; 1024];
                let long = DragQueryFileW(list, i, Some(&mut path)) as usize;
                files.push(PathBuf::from(String::from_utf16_lossy(&path[..long])));
            }
        }
        let _ = CloseClipboard();
        files
    }
}

fn is_on(name: &str) -> bool {
    number(USER, KEY, name) != Some(0)
}

pub fn may_notify() -> bool {
    is_on("Notify")
}

pub fn set_notify(on: bool) {
    set_number(KEY, "Notify", on as u32);
}

/// Whether the program goes on without its window, so that it can tell about new messages.
pub fn stays() -> bool {
    is_on("Stay")
}

pub fn set_stays(on: bool) {
    set_number(KEY, "Stay", on as u32);
}

fn is_wanted(name: &str) -> bool {
    number(USER, KEY, name) == Some(1)
}

/// Whether others see that something is being written here.
pub fn tells_typing() -> bool {
    is_wanted("Tell typing")
}

pub fn set_tells_typing(on: bool) {
    set_number(KEY, "Tell typing", on as u32);
}

/// Whether the person of a conversation is shown beside it.
pub fn shows_profile() -> bool {
    is_on("Profile")
}

pub fn set_shows_profile(on: bool) {
    set_number(KEY, "Profile", on as u32);
}

/// Whether the people of a server are shown beside the conversation.
pub fn shows_people() -> bool {
    is_wanted("People list")
}

pub fn set_shows_people(on: bool) {
    set_number(KEY, "People list", on as u32);
}

/// How others see this account.
pub fn presence() -> Presence {
    match number(USER, KEY, "Presence") {
        Some(1) => Presence::Idle,
        Some(2) => Presence::Busy,
        Some(3) => Presence::Offline,
        _ => Presence::Online,
    }
}

pub fn set_presence(presence: Presence) {
    set_number(KEY, "Presence", presence as u32);
}

/// What this account says about itself.
pub fn words() -> String {
    text(USER, KEY, "Words").unwrap_or_default()
}

pub fn set_words(words: &str) {
    kit::registry::set_text(KEY, "Words", words);
}

/// Whether the window is left out when the screen is shared or recorded.
pub fn is_hidden() -> bool {
    is_wanted("Hidden")
}

pub fn set_hidden(on: bool) {
    set_number(KEY, "Hidden", on as u32);
}

/// Keeps how loud people are, by their number.
const PEOPLE: &str = if cfg!(feature = "rehearse") { r"Software\ksuite\Kcord rehearsal\People" } else { r"Software\ksuite\Kcord\People" };

/// How this account speaks and hears, as it was last.
pub fn taste() -> Taste {
    let loud = |name| number(USER, KEY, name).filter(|loud| *loud <= 400).unwrap_or(100).into();
    let volumes = values(USER, PEOPLE).iter().filter_map(|who| Some((Id(who.parse().ok()?), number(USER, PEOPLE, who)? as f32 / 100.0))).collect();
    Taste {
        is_muted: is_wanted("Muted").into(),
        is_deaf: is_wanted("Deaf").into(),
        is_open: is_wanted("Always send").into(),
        gain: loud("Own volume"),
        volume: loud("Volume"),
        devices: (text(USER, KEY, "Microphone").unwrap_or_default(), text(USER, KEY, "Speakers").unwrap_or_default()).into(),
        volumes: Mutex::new(volumes),
    }
}

pub fn keep_taste(taste: &Taste) {
    [("Muted", &taste.is_muted), ("Deaf", &taste.is_deaf), ("Always send", &taste.is_open)].iter().for_each(|(name, on)| set_number(KEY, name, on.load(Relaxed) as u32));
    [("Own volume", &taste.gain), ("Volume", &taste.volume)].iter().for_each(|(name, loud)| set_number(KEY, name, loud.load(Relaxed)));
    let devices = taste.devices.lock().unwrap();
    [("Microphone", &devices.0), ("Speakers", &devices.1)].iter().for_each(|(name, id)| set_text(KEY, name, id));
}

/// Remembers how loud somebody is here. As loud as everybody needs no note.
pub fn keep_loudness(who: Id, loud: u32) {
    match loud {
        100 => kit::registry::forget(PEOPLE, &who.to_string()),
        _ => set_number(PEOPLE, &who.to_string(), loud),
    }
}

/// Which look was chosen, and whether something moves in it.
pub fn look() -> usize {
    number(USER, KEY, "Look").unwrap_or(0) as usize
}

pub fn set_look(look: usize) {
    set_number(KEY, "Look", look as u32);
}

pub fn moves() -> bool {
    is_on("Moves")
}

pub fn set_moves(on: bool) {
    set_number(KEY, "Moves", on as u32);
}

/// Whether somebody has read what Discord may do about programs like this one.
pub fn is_warned() -> bool {
    is_wanted("Warned")
}

pub fn set_warned() {
    set_number(KEY, "Warned", 1);
}

/// Whether Discord's own app stands in the window instead of Kcord's view.
pub fn uses_app() -> bool {
    is_wanted("Discord's app")
}

pub fn set_uses_app(on: bool) {
    set_number(KEY, "Discord's app", on as u32);
}

/// The look of Discord's own app, which begins with the suite's.
pub fn app_look() -> usize {
    number(USER, KEY, "App look").map_or(crate::dress::SUITES, |look| look as usize)
}

pub fn set_app_look(look: usize) {
    set_number(KEY, "App look", look as u32);
}

/// Whether the keys for muting and deafening also work while another program is in front.
pub fn hears_keys() -> bool {
    is_wanted("Keys")
}

pub fn set_hears_keys(on: bool) {
    set_number(KEY, "Keys", on as u32);
}

thread_local! {
    static WATCHER: Cell<Option<(Win, u32)>> = const { Cell::new(None) };
}

/// Sends the message whenever another window comes to the front, is moved, or goes down to the taskbar.
pub fn watch_windows(win: Win, message: u32) {
    unsafe extern "system" fn happened(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
        WATCHER.get().iter().for_each(|(win, message)| win.post(*message, 0, 0));
    }
    if WATCHER.replace(Some((win, message))).is_none() {
        unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, None, Some(happened), 0, 0, WINEVENT_OUTOFCONTEXT) };
    }
}

/// The same keys that Discord has for it. Windows hands them to this window, whoever else is in front.
pub fn hear_keys(win: Win, on: bool) {
    for (id, key) in [(MUTE, b'M'), (DEAFEN, b'D')] {
        let _ = unsafe {
            match on {
                true => RegisterHotKey(Some(win.hwnd), id as i32, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, key as u32),
                false => UnregisterHotKey(Some(win.hwnd), id as i32),
            }
        };
    }
}

/// Which colour the upper edge of Discord's app had last, so that the window opens with it.
pub fn app_colour() -> Option<u32> {
    number(USER, KEY, "App colour").filter(|colour| *colour <= 0xFF_FFFF)
}

pub fn set_app_colour(colour: u32) {
    set_number(KEY, "App colour", colour);
}

/// Whether Discord threw Kcord's own view out the last time.
pub fn was_refused() -> bool {
    is_wanted("Refused")
}

pub fn set_refused(on: bool) {
    set_number(KEY, "Refused", on as u32);
}

/// What `WM_HOTKEY` brings.
pub const MUTE: usize = 1;
pub const DEAFEN: usize = 2;

/// Marks the window during calls, so that no update comes in between.
pub fn mark_busy(win: Win, on: bool) {
    const MARK: PCWSTR = w!("ksuite busy");
    unsafe {
        let _ = match on {
            true => SetPropW(win.hwnd, MARK, Some(HANDLE(1 as _))),
            false => RemovePropW(win.hwnd, MARK).map(|_| ()),
        };
    }
}

pub fn hide_from_screens(win: Win) {
    let how = if is_hidden() { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    let _ = unsafe { SetWindowDisplayAffinity(win.hwnd, how) };
}

/// Windows writes notifications down, so they go once they have been seen.
pub fn clear_notices() {
    let _ = ToastNotificationManager::History().and_then(|history| history.ClearWithId(&HSTRING::from(ID)));
}

/// Shows a notification like every other program does. A click on it starts this program once more,
/// which then only calls the window that is there.
pub fn notify(title: &str, text: &str) {
    if may_notify() {
        let _ = show_notice(title, text);
    }
}

const ID: &str = if cfg!(feature = "rehearse") { "KSuite.Kcord.Rehearsal" } else { "KSuite.Kcord" };
const ENTRY: &str = if cfg!(feature = "rehearse") { r"Software\Classes\AppUserModelId\KSuite.Kcord.Rehearsal" } else { r"Software\Classes\AppUserModelId\KSuite.Kcord" };

/// Takes this program out of Windows' list of those that send notifications.
pub fn forget() {
    for key in [ENTRY, KEY] {
        values(USER, key).iter().for_each(|name| kit::registry::forget(key, name));
    }
    let _ = std::fs::remove_file(kit::settings::folder().join("kcord problem.txt"));
    crate::page::forget();
    crate::plugins::forget();
}

fn show_notice(title: &str, text: &str) -> Result<()> {
    let own = std::env::current_exe().unwrap_or_default();
    [("DisplayName", "Kcord"), ("IconUri", &own.to_string_lossy()), ("LaunchUri", &own.to_string_lossy())].iter().for_each(|(name, value)| set_text(ENTRY, name, value));
    let notice = XmlDocument::new()?;
    notice.LoadXml(&HSTRING::from("<toast><visual><binding template='ToastGeneric'><text/><text/></binding></visual></toast>"))?;
    let lines = notice.GetElementsByTagName(&HSTRING::from("text"))?;
    for (at, words) in [title, text].into_iter().enumerate() {
        // As plain text, whatever somebody wrote.
        let words: String = words.chars().filter(|c| !c.is_control()).take(300).collect();
        lines.Item(at as u32)?.AppendChild(&notice.CreateTextNode(&HSTRING::from(words))?)?;
    }
    let notice = ToastNotification::CreateToastNotification(&notice)?;
    notice.SetSuppressPopup(crate::home::is_rehearsal())?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID))?.Show(&notice)
}

/// The window of the copy of this program that already runs.
pub fn running() -> Option<HWND> {
    let own = std::env::current_exe().ok()?;
    let mut last = None;
    while let Ok(window) = unsafe { FindWindowExW(None, last, w!("ksuite"), w!("Kcord")) } {
        let mut id = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
        if kit::program::path_of(id).eq_ignore_ascii_case(&own.to_string_lossy()) {
            return Some(window);
        }
        last = Some(window);
    }
    None
}

pub fn keep_size((w, h): (i32, i32)) {
    set_number(KEY, "Width", w as u32);
    set_number(KEY, "Height", h as u32);
}

pub fn kept_size() -> Option<(i32, i32)> {
    let read = |name| number(USER, KEY, name).map(|n| n as i32).filter(|n| (300..10_000).contains(n));
    Some((read("Width")?, read("Height")?))
}
