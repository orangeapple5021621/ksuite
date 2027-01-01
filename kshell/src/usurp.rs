//! Puts our Settings in the place of Windows' own when another program opens those. Windows offers no way
//! to say that its address leads somewhere else, so its window is kept out of sight until it has told which
//! page it shows. The one page that only Windows can offer comes into view then.

use crate::adopt::{close, end, hand_over, is_veiled, veil};
use crate::running::store_app;
use crate::status;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{CreateEventW, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetClassNameW, IsWindow};

const SETTINGS: &str = "windows.immersivecontrolpanel";
const PROGRAM: PCWSTR = w!("SystemSettings.exe");
/// Only on the first page of all, which shows parts of others as well.
const WELCOME: &str = "SystemHeroContentStack";

/// How the names of the parts on a page begin, and our page for them; empty where only Windows has it.
/// These names are the same in every language.
const PARTS: [(&str, &str); 37] = [
    ("Connections_InternetSharing", "network"),
    ("Users_SignInOptions", ""),
    ("Language_", "time"),
    ("Vpn_", "adapters"),
    ("Input_Touchpad", "mouse"),
    ("StorageSense_App", "apps"),
    ("StorageSense", "storage"),
    ("Display_", "display"),
    ("AdvancedGraphics", "gaming"),
    ("Gaming_", "gaming"),
    ("Audio_", "sound"),
    ("Notifications_", "notifications"),
    ("PowerAndSleep", "power"),
    ("BatterySaver", "power"),
    ("Clipboard_", "mouse"),
    ("PCSystem_", "about"),
    ("Recovery_", "about"),
    ("Misc_", "about"),
    ("Developer_", "about"),
    ("Device", "devices"),
    ("Printer", "devices"),
    ("Usb_", "devices"),
    ("Input_", "mouse"),
    ("Keyboard_", "mouse"),
    ("Proxy_", "network"),
    ("Connections_", "network"),
    ("DataUsage_", "network"),
    ("Network_", "network"),
    ("Personalize_AccountPicture", "account"),
    ("Users_UserTile", "account"),
    ("Personalize_Background", "wallpaper"),
    ("Personalize_", "look"),
    ("DefaultApps_", "apps"),
    ("Apps_", "apps"),
    ("DateTime_", "time"),
    ("CapabilityAccess_", "privacy"),
    ("MusUpdate_", "updates"),
];

/// Stays empty when it is the first page that Windows' Settings show.
const SHY: &str = "ms-settings:signinoptions";
const SHY_PART: &str = "SystemSettings_Users_SignInOptions";
const NEIGHBOUR: &str = "ms-settings:yourinfo";
const NEIGHBOUR_PART: &str = "SystemSettings_Personalize_AccountPicture";
/// Exists while the neighbour is only there to get the shy page going.
const HOLD: PCWSTR = w!("Local\\ksuite holds a page");
/// Exists while the suite itself asks for one of Windows' pages.
const WANTED: PCWSTR = w!("Local\\ksuite wants a page of Windows");

#[derive(Debug, PartialEq)]
enum Shown {
    /// Nothing that says what it is, yet.
    Coming,
    /// A list of other pages.
    Overview,
    Page(&'static str),
    Unknown,
}

pub fn is_frame(window: HWND) -> bool {
    let mut class = [0u16; 32];
    let length = unsafe { GetClassNameW(window, &mut class) } as usize;
    class[..length] == *unsafe { w!("ApplicationFrameWindow").as_wide() }
}

/// A frame for an app from the Store was just made. Whose it is turns out some milliseconds later, and
/// it comes into view some more after that.
pub fn made(window: HWND) {
    let window = window.0 as isize;
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let (window, start) = (HWND(window as *mut _), Instant::now());
        while start.elapsed() < Duration::from_millis(800) {
            match unsafe { store_app(window) } {
                app if app.is_empty() => std::thread::sleep(Duration::from_millis(2)),
                app if app.starts_with(SETTINGS) => {
                    veil(window, true);
                    return hand_over(window, "--usurp", |window| veil(window, false));
                }
                _ => return,
            }
        }
    });
}

/// Opens one of Windows' own pages, and has the bar leave it in place this time.
pub fn open_theirs(address: &str) {
    /// Until the bar has seen the window.
    const LEAST: Duration = Duration::from_secs(3);
    let wanted = unsafe { CreateEventW(None, true, false, WANTED) };
    lead_in(address);
    crate::apps::execute(address, "open");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(12) && (start.elapsed() < LEAST || frame().is_none_or(is_veiled)) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = wanted.and_then(|wanted| unsafe { CloseHandle(wanted) });
}

/// Gets Windows' Settings going, out of sight, if `address` would come up empty otherwise.
fn lead_in(address: &str) {
    if address != SHY || status::running(PROGRAM).is_some() {
        return;
    }
    let Ok(hold) = (unsafe { CreateEventW(None, true, false, HOLD) }) else { return };
    crate::apps::execute(NEIGHBOUR, "open");
    if comes(NEIGHBOUR_PART, Duration::from_secs(5)) {
        // Asked too early, Windows forgets the second page.
        std::thread::sleep(Duration::from_millis(300));
        for _ in 0..3 {
            crate::apps::execute(address, "open");
            if comes(SHY_PART, Duration::from_millis(1500)) {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(hold) };
}

/// Waits until Windows' Settings show a page with a part of that name.
fn comes(name: &str, patience: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < patience {
        if frame().and_then(|window| unsafe { parts(window) }.ok()).is_some_and(|parts| parts.iter().any(|part| part.starts_with(name))) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    false
}

/// The window of Windows' Settings.
fn frame() -> Option<HWND> {
    let mut window = HWND::default();
    loop {
        window = unsafe { FindWindowExW(None, Some(window), w!("ApplicationFrameWindow"), None) }.ok()?;
        if unsafe { store_app(window) }.starts_with(SETTINGS) {
            return Some(window);
        }
    }
}

fn is_there(event: PCWSTR) -> bool {
    unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, event).map(|event| CloseHandle(event)) }.is_ok()
}

/// `--usurp WINDOW`: opens our page and closes the window, or shows it after all.
pub fn usurp(window: HWND) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let start = Instant::now();
    while is_there(HOLD) && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let own = (!is_there(WANTED)).then(|| page_of(window)).flatten().filter(|page| !page.is_empty()).zip(kit::sibling("ksettings.exe"));
    let opened = own.is_some_and(|(page, program)| std::process::Command::new(program).arg(page).spawn().is_ok());
    if opened {
        close(window);
        // It would linger, and it hangs when it is wanted again while it is still winding down.
        if let Some(left) = status::running(PROGRAM).filter(|left| status::program_of(*left).to_lowercase().contains(r"\immersivecontrolpanel\")) {
            end(left);
        }
    } else {
        veil(window, false);
        kit::window::switch_to(window);
    }
}

fn page_of(window: HWND) -> Option<&'static str> {
    const PATIENCE: Duration = Duration::from_secs(4);
    /// Parts arrive one after another, and the first ones may be strangers.
    const ALMOST: Duration = Duration::from_millis(500);
    let (start, mut unsure) = (Instant::now(), None);
    while start.elapsed() < PATIENCE && unsafe { IsWindow(Some(window)) }.as_bool() {
        let shown = unsafe { parts(window) }.map_or(Shown::Coming, |parts| read(&parts));
        let since = *unsure.get_or_insert_with(Instant::now);
        match shown {
            Shown::Page(page) => return Some(page),
            Shown::Overview if since.elapsed() > ALMOST => return Some("display"),
            Shown::Unknown if since.elapsed() > ALMOST => return None,
            Shown::Coming => unsure = None,
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    None
}

fn read(parts: &[String]) -> Shown {
    let mut found = Shown::Coming;
    for part in parts {
        if part == WELCOME {
            return Shown::Page("display");
        }
        if let Some(name) = part.strip_prefix("SystemSettings").and_then(|name| name.strip_prefix(['_', '.'])) {
            match PARTS.iter().find(|(start, _)| name.starts_with(start)) {
                Some((_, page)) => return Shown::Page(page),
                None => found = Shown::Unknown,
            }
        } else if part == "settingPagesList" && found == Shown::Coming {
            found = Shown::Overview;
        }
    }
    found
}

unsafe fn parts(window: HWND) -> Result<Vec<String>> {
    let automation: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
    let request = automation.CreateCacheRequest()?;
    request.AddProperty(UIA_AutomationIdPropertyId)?;
    let all = automation.ElementFromHandle(window)?.FindAllBuildCache(TreeScope_Descendants, &automation.CreateTrueCondition()?, &request)?;
    (0..all.Length()?).map(|i| Ok(all.GetElement(i)?.CachedAutomationId()?.to_string())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(parts: &[&str]) -> Shown {
        read(&parts.iter().map(|part| part.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn pages_are_told_by_their_parts() {
        assert_eq!(page(&["TitleBar", "SettingsLabel", "PermanentNavigationView"]), Shown::Coming);
        assert_eq!(page(&["TitleBar", "SystemSettings_Display_MultiMonitors_Canvas"]), Shown::Page("display"));
        assert_eq!(page(&["SystemSettings_StorageSense_AppSizesListFilter_DisplayStringValue"]), Shown::Page("apps"));
        assert_eq!(page(&["SystemSettings.StorageSenseHandlers.CAppSizesDriveSelector"]), Shown::Page("storage"));
        assert_eq!(page(&["PageProgressRing", "SystemSettings_Users_SignInOptionsForDeviceList_ListView"]), Shown::Page(""));
        assert_eq!(page(&["SystemSettings_Something_New", "SystemSettings_Audio_Output"]), Shown::Page("sound"));
        assert_eq!(page(&["SettingsLabel", WELCOME, "SystemSettings_PCSystem_RenamePC_HyperlinkButton"]), Shown::Page("display"));
        assert_eq!((page(&["settingPagesList"]), page(&["SystemSettings_Something_New"])), (Shown::Overview, Shown::Unknown));
    }

    #[test]
    fn every_page_of_ours_exists() {
        assert!(PARTS.iter().all(|(_, page)| page.is_empty() || kit::pages::PAGES.iter().map(|known| known.own).chain(kit::pages::OTHERS.iter().map(|(own, _)| *own)).any(|own| own == *page)));
    }
}
