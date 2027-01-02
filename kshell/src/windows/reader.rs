//! Reads what the bar shows from Windows.

use crate::status::{clock, media, plays, take_orders, Media, Order, Status, MEDIA_CHANGED};
use kit::cpu::Processor;
use kit::gpu::Gpu;
use kit::settings::Settings;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_NONE, ASSOCSTR_EXECUTABLE};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Default)]
pub struct Reader {
    processor: Processor,
    browser: String,
    /// When Windows was last asked for its browser, unless the settings name one.
    asked: Option<Instant>,
    known: HashMap<u32, bool>,
    /// Present only while the bar shows it.
    gpu: Option<Gpu>,
    half_day: bool,
    pub browser_windows: Vec<HWND>,
}

impl Reader {
    pub fn new(settings: &Settings, with_gpu: bool) -> Self {
        let chosen = settings.text("browser");
        let is_open = chosen.is_empty();
        let browser = if is_open { default_browser().unwrap_or_default() } else { chosen.to_string() };
        Self {
            browser: browser.to_lowercase(),
            asked: is_open.then(Instant::now),
            gpu: with_gpu.then(Gpu::find).flatten(),
            half_day: settings.text("clock") == "12",
            ..Default::default()
        }
    }

    pub fn browser_path(&self) -> &str {
        &self.browser
    }

    fn ask_again(&mut self) {
        if self.asked.is_none_or(|asked| asked.elapsed() < Duration::from_secs(60)) {
            return;
        }
        self.asked = Some(Instant::now());
        let now = default_browser().unwrap_or_default().to_lowercase();
        if now != self.browser {
            self.browser = now;
            self.known.clear();
        }
    }

    pub fn read(&mut self, long_clock: bool) -> Status {
        self.ask_again();
        let mut status = Status {
            cpu: (self.processor.load().unwrap_or(0.0) * 100.0).round() as u32,
            memory: memory(),
            gpu: self.gpu.as_mut().map_or(0, |gpu| (gpu.load() * 100.0).round() as u32),
            clock: clock(long_clock, self.half_day),
            browser: self.browser_title(),
            ..Default::default()
        };
        status.catch_up();
        status
    }

    /// The title of the browser window used last, without the program's name.
    fn browser_title(&mut self) -> Option<String> {
        let mut windows: Vec<HWND> = Vec::new();
        unsafe { EnumWindows(Some(collect), LPARAM(&mut windows as *mut _ as isize)).ok()? };
        windows.retain(|window| self.is_browser(*window));
        self.browser_windows = windows;
        let mut title = [0u16; 256];
        let length = unsafe { GetWindowTextW(*self.browser_windows.first()?, &mut title) } as usize;
        let title = String::from_utf16_lossy(&title[..length]);
        Some(title.rsplit_once(" - ").map_or(title.clone(), |(page, _)| page.to_string()))
    }

    fn is_browser(&mut self, window: HWND) -> bool {
        let mut id = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
        if self.known.len() > 64 {
            self.known.clear();
        }
        let browser = &self.browser;
        *self.known.entry(id).or_insert_with(|| program_of(id).to_lowercase() == *browser)
    }
}

unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    let mut class = [0u16; 24];
    let length = GetClassNameW(window, &mut class) as usize;
    let class = &class[..length];
    let browser_like = class == w!("Chrome_WidgetWin_1").as_wide() || class == w!("MozillaWindowClass").as_wide();
    let plain = !WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32).contains(WS_EX_TOOLWINDOW);
    if browser_like && plain && IsWindowVisible(window).as_bool() && GetWindowTextLengthW(window) > 0 {
        (*(list.0 as *mut Vec<HWND>)).push(window);
    }
    true.into()
}

pub fn program_of(id: u32) -> String {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) else { return String::new() };
        let (mut path, mut length) = ([0u16; 1024], 1024);
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
        let _ = CloseHandle(process);
        read.map_or(String::new(), |_| String::from_utf16_lossy(&path[..length as usize]))
    }
}

/// The program whose sound a process plays: a web page's engine plays for the program that shows it.
fn sounding(mut id: u32) -> String {
    let mut program = program_of(id);
    for _ in 0..3 {
        if !program.ends_with("\\msedgewebview2.exe") {
            break;
        }
        id = parent_of(id);
        program = program_of(id);
    }
    program
}

fn parent_of(id: u32) -> u32 {
    process(|entry| entry.th32ProcessID == id).map_or(0, |entry| entry.th32ParentProcessID)
}

pub fn is_running(file: PCWSTR) -> bool {
    running(file).is_some()
}

/// The process of a program, by the name of its file.
pub fn running(file: PCWSTR) -> Option<u32> {
    let file = unsafe { file.as_wide() };
    process(|entry| entry.szExeFile.starts_with(file) && entry.szExeFile[file.len()] == 0).map(|entry| entry.th32ProcessID)
}

fn process(is_it: impl Fn(&PROCESSENTRY32W) -> bool) -> Option<PROCESSENTRY32W> {
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list, &mut entry);
        while more.is_ok() && !is_it(&entry) {
            more = Process32NextW(list, &mut entry);
        }
        let _ = CloseHandle(list);
        more.is_ok().then_some(entry)
    }
}

/// The one that Windows opens pages with, even if the user's choice has been uninstalled.
pub fn default_browser() -> Option<String> {
    let (mut path, mut length) = ([0u16; 1024], 1024);
    let into = PWSTR(path.as_mut_ptr());
    unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, w!("https"), w!("open"), Some(into), &mut length).ok().ok()? };
    unsafe { into.to_string().ok() }
}

fn memory() -> u32 {
    let mut state = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let _ = unsafe { GlobalMemoryStatusEx(&mut state) };
    state.dwMemoryLoad
}

/// Follows the current player on its own thread, woken only when something changes.
pub fn watch_media(target: HWND) {
    let orders = take_orders();
    let target = target.0 as isize;
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let Ok(manager) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|r| r.join()) else { return };
        let _ = manager.CurrentSessionChanged(&TypedEventHandler::new(|_, _| {
            media(Order::Refresh);
            Ok(())
        }));
        let mut followed = None;
        media(Order::Refresh);
        while let Ok(order) = orders.recv() {
            let session = manager.GetCurrentSession().ok();
            if session != followed {
                if let Some(session) = &session {
                    let _ = session.MediaPropertiesChanged(&TypedEventHandler::new(|_, _| {
                        media(Order::Refresh);
                        Ok(())
                    }));
                    let _ = session.PlaybackInfoChanged(&TypedEventHandler::new(|_, _| {
                        media(Order::Refresh);
                        Ok(())
                    }));
                }
                followed = session.clone();
            }
            let current = session.and_then(|session| follow(&session, order).ok()).unwrap_or_default();
            if plays(current) {
                let _ = unsafe { PostMessageW(Some(HWND(target as *mut _)), MEDIA_CHANGED, WPARAM(0), LPARAM(0)) };
            }
        }
    });
}

fn follow(session: &GlobalSystemMediaTransportControlsSession, order: Order) -> Result<Media> {
    match order {
        Order::Refresh => {}
        Order::Toggle => _ = session.TryTogglePlayPauseAsync()?.join(),
        Order::Next => _ = session.TrySkipNextAsync()?.join(),
        Order::Previous => _ = session.TrySkipPreviousAsync()?.join(),
    }
    let about = session.TryGetMediaPropertiesAsync()?.join()?;
    let status = session.GetPlaybackInfo()?.PlaybackStatus()?;
    Ok(Media {
        title: about.Title()?.to_string(),
        artist: about.Artist()?.to_string(),
        playing: status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing,
    })
}

/// One program's volume in the mixer.
pub struct Channel {
    pub name: String,
    control: ISimpleAudioVolume,
}

impl Channel {
    pub fn level(&self) -> f32 {
        unsafe { self.control.GetMasterVolume() }.unwrap_or(0.0)
    }

    pub fn set(&self, level: f32) {
        let _ = unsafe { self.control.SetMasterVolume(level, std::ptr::null()) };
    }
}

pub fn mixer() -> Result<Vec<Channel>> {
    let mut channels: Vec<Channel> = Vec::new();
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let manager: IAudioSessionManager2 = devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        for i in 0..sessions.GetCount()? {
            let session: IAudioSessionControl2 = sessions.GetSession(i)?.cast()?;
            if session.GetState()? == AudioSessionStateExpired || session.IsSystemSoundsSession() == S_OK {
                continue;
            }
            let program = sounding(session.GetProcessId()?);
            let name = program.rsplit('\\').next().unwrap_or_default().trim_end_matches(".exe");
            let name = match crate::apps::suite_name(&program) {
                Some(name) => name.to_string(),
                None => name.chars().take(1).flat_map(char::to_uppercase).chain(name.chars().skip(1)).collect::<String>().replace('_', " "),
            };
            if !name.is_empty() && !channels.iter().any(|c| c.name.eq_ignore_ascii_case(&name)) {
                channels.push(Channel { name, control: session.cast()? });
            }
        }
    }
    Ok(channels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_found_through_what_it_started() {
        use std::os::windows::process::CommandExt;
        let mut child = std::process::Command::new("ping").args(["-n", "9", "127.0.0.1"]).creation_flags(0x0800_0000).spawn().unwrap();
        let (parent, own) = (parent_of(child.id()), sounding(std::process::id()));
        child.kill().unwrap();
        assert_eq!(parent, std::process::id());
        assert_eq!(own, program_of(parent));
        assert_eq!(parent_of(u32::MAX), 0);
        assert!(is_running(w!("winlogon.exe")) && !is_running(w!("winlogon")));
    }

    /// `cargo test --release -p kshell cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn reading_cost() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let mut reader = Reader::new(&Settings::load(), true);
        let time = |name: &str, work: &mut dyn FnMut()| {
            work();
            let start = std::time::Instant::now();
            (0..30).for_each(|_| work());
            println!("{name}: {:.1?}", start.elapsed() / 30);
        };
        time("volume", &mut || _ = crate::volume::read());
        time("processor", &mut || _ = reader.processor.load());
        time("graphics", &mut || _ = reader.gpu.as_mut().map(|gpu| gpu.load()));
        time("browser", &mut || _ = reader.browser_title());
        time("memory", &mut || _ = memory());
        time("mixer", &mut || _ = mixer());
    }
}
