//! Addresses that belong to other programs, such as a game's. The engine drops them without a word, so they are opened
//! from here, and only after somebody has said yes: once, or for good.

use crate::text::*;
use cef::*;
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Where Chromium keeps what was allowed for good, so what was chosen there before still counts.
const KEPT: &str = "protocol_handler.allowed_origin_protocol_pairs";
/// Kinds that the engine or Tangerine opens itself.
const OWN: [&str; 11] = ["about", "blob", "data", "devtools", "file", "filesystem", "isolated-app", "tangerine", "view-source", "ws", "wss"];
/// Kinds that reach into Windows instead of opening a program, so no page gets them. The first ones are Chromium's.
const NEVER: [&str; 20] = [
    "afp", "disk", "disks", "hcp", "ie.http", "javascript", "mk", "ms-help", "nntp", "res", "shell", "vbscript", "vnd.ms.radio",
    "ms-cxh", "ms-cxh-full", "ms-msdt", "ms-officecmd", "search", "search-ms", "ms-appinstaller",
];
const LONGEST: usize = 8192;
/// A page may start a program by itself no more often than this.
const PAUSE: Duration = Duration::from_secs(2);
const OPENS: i32 = 100;

static ASKS: AtomicBool = AtomicBool::new(false);
static STARTED: Mutex<Option<Instant>> = Mutex::new(None);
/// Sites that were told no. They may ask again once somebody clicks something there.
static REFUSED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// What kind of address it is, if another program opens it.
fn kind_of(address: &str) -> Option<String> {
    let kind = address.split_once(':')?.0.to_ascii_lowercase();
    let is_ours = kind.starts_with("http") || kind.starts_with("chrome") || OWN.contains(&kind.as_str());
    (!kind.is_empty() && !is_ours && kind.bytes().all(|letter| letter.is_ascii_alphanumeric() || b"+-.".contains(&letter))).then_some(kind)
}

/// `https://www.example.com` of a longer address.
fn site_of(address: &str) -> Option<&str> {
    let start = address.find("://")? + 3;
    let end = address[start..].find(['/', '?', '#']).map_or(address.len(), |end| start + end);
    (address.starts_with("http") && end > start).then(|| &address[..end])
}

/// The page that asks. A frame made only for this has just its parent to go by.
fn asked_by(frame: &Frame) -> String {
    let above = std::iter::successors(Some(frame.clone()), |frame| frame.parent());
    above.map(|frame| plain(&frame.url())).find_map(|address| site_of(&address).map(String::from)).unwrap_or_default()
}

/// Nothing in it may end the text that a program is started with.
fn harmless(address: &str) -> String {
    address.bytes().fold(String::with_capacity(address.len()), |mut text, byte| {
        if byte <= b' ' || byte >= 0x7f || b"\"<>\\^`{|}".contains(&byte) {
            text.push_str(&format!("%{byte:02X}"));
        } else {
            text.push(byte as char);
        }
        text
    })
}

/// Takes the address if it belongs to another program. The engine then leaves it alone.
pub fn takes(browser: Option<&mut Browser>, frame: Option<&Frame>, address: &str, by_hand: bool) -> bool {
    let Some(kind) = kind_of(address) else { return false };
    let (Some(browser), Some(frame)) = (browser, frame) else { return true };
    if address.len() > LONGEST || NEVER.contains(&kind.as_str()) {
        return true;
    }
    let (site, address) = (asked_by(frame), harmless(address));
    if is_allowed(browser, &site, &kind) {
        if by_hand || has_rested() {
            std::thread::spawn(move || open(&address));
        }
        return true;
    }
    if !may_ask(&site, by_hand) || ASKS.swap(true, Relaxed) {
        return true;
    }
    let (id, over) = (browser.identifier(), browser.host().map_or(0, |host| host.window_handle().0 as isize));
    std::thread::spawn(move || {
        let answer = program_for(&kind).map(|program| ask(over, &program, &site));
        ASKS.store(false, Relaxed);
        match answer {
            Some((true, for_good)) => {
                if for_good {
                    post_task(ThreadId::UI, Some(&mut Allow::new(id, site, kind)));
                }
                open(&address);
            }
            Some(_) => refuse(site),
            None => {}
        }
    });
    true
}

fn has_rested() -> bool {
    STARTED.lock().is_ok_and(|started| started.is_none_or(|started| started.elapsed() > PAUSE))
}

fn may_ask(site: &str, by_hand: bool) -> bool {
    let Ok(mut refused) = REFUSED.lock() else { return false };
    let refused = refused.get_or_insert_default();
    if by_hand {
        refused.remove(site);
    }
    !refused.contains(site)
}

fn refuse(site: String) {
    if let Ok(mut refused) = REFUSED.lock() {
        refused.get_or_insert_default().insert(site);
    }
}

fn is_allowed(browser: &Browser, site: &str, kind: &str) -> bool {
    let kept = browser.host().and_then(|host| host.request_context()).and_then(|profile| profile.preference(Some(&string(KEPT))));
    // What is inside a list ends with the list, so that one has to outlive the question.
    kept.and_then(|kept| kept.dictionary()).is_some_and(|sites| sites.dictionary(Some(&string(site))).is_some_and(|kinds| kinds.bool(Some(&string(kind))) == 1))
}

fn can_be_kept(site: &str) -> bool {
    site.starts_with("https://")
}

wrap_task! {
    struct Allow {
        browser: i32,
        site: String,
        kind: String,
    }

    impl Task {
        fn execute(&self) {
            let profile = browser_host_get_browser_by_identifier(self.browser).and_then(|browser| browser.host()).and_then(|host| host.request_context());
            let (Some(profile), Some(mut value)) = (profile, value_create()) else { return };
            let known = profile.preference(Some(&string(KEPT))).and_then(|kept| kept.dictionary()).and_then(|sites| sites.copy(0));
            let Some(mut sites) = known.or_else(dictionary_value_create) else { return };
            let kinds = sites.dictionary(Some(&string(&self.site))).and_then(|kinds| kinds.copy(0)).or_else(dictionary_value_create);
            let Some(mut kinds) = kinds else { return };
            kinds.set_bool(Some(&string(&self.kind)), 1);
            sites.set_dictionary(Some(&string(&self.site)), Some(&mut kinds));
            value.set_dictionary(Some(&mut sites));
            profile.set_preference(Some(&string(KEPT)), Some(&mut value), Some(&mut string(" ")));
        }
    }
}

/// The name of the program that opens such addresses.
fn program_for(kind: &str) -> Option<String> {
    let about = |what| unsafe {
        let (mut text, mut long) = ([0u16; 300], 300);
        AssocQueryStringW(ASSOCF_IS_PROTOCOL, what, &HSTRING::from(kind), None, Some(PWSTR(text.as_mut_ptr())), &mut long).ok().ok()?;
        Some(String::from_utf16_lossy(&text[..(long as usize).saturating_sub(1)])).filter(|text| !text.is_empty())
    };
    // Windows' own question which program to take stands in where there is none.
    let is_none = about(ASSOCSTR_EXECUTABLE).is_some_and(|program| program.to_ascii_lowercase().ends_with("openwith.exe"));
    about(ASSOCSTR_FRIENDLYAPPNAME).filter(|_| !is_none).map(|name| name.chars().take(60).collect())
}

/// Returns whether to open it, and whether that goes for the next times too.
fn ask(over: isize, program: &str, site: &str) -> (bool, bool) {
    type Dialog = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;
    let name = site.split_once("://").map_or("A page", |(_, name)| name);
    let (title, question) = (HSTRING::from("Tangerine"), HSTRING::from(format!("Open {program}?")));
    let (about, always) = (HSTRING::from(format!("{name} wants to open this program.")), HSTRING::from(format!("Always allow {name} to open it")));
    let open = HSTRING::from(format!("Open {program}"));
    let buttons = [TASKDIALOG_BUTTON { nButtonID: OPENS, pszButtonText: PCWSTR(open.as_ptr()) }];
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: HWND(over as *mut c_void),
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW | TDF_SIZE_TO_CONTENT,
        dwCommonButtons: TDCBF_CANCEL_BUTTON,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        pszMainInstruction: PCWSTR(question.as_ptr()),
        pszContent: PCWSTR(about.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: IDCANCEL.0,
        pszVerificationText: if can_be_kept(site) { PCWSTR(always.as_ptr()) } else { PCWSTR::null() },
        ..Default::default()
    };
    let (mut pressed, mut for_good) = (0, BOOL(0));
    unsafe {
        // Only there in the newer of Windows' two libraries of this name, which programs without a manifest don't get.
        let dialog = LoadLibraryW(w!("comctl32.dll")).ok().and_then(|library| GetProcAddress(library, s!("TaskDialogIndirect")));
        let Some(dialog) = dialog else { return (false, false) };
        let dialog: Dialog = std::mem::transmute(dialog);
        let shown = dialog(&config, &mut pressed, std::ptr::null_mut(), &mut for_good).is_ok();
        (shown && pressed == OPENS, for_good.as_bool())
    }
}

fn open(address: &str) {
    if let Ok(mut started) = STARTED.lock() {
        *started = Some(Instant::now());
    }
    let folder = HSTRING::from(std::env::var_os("SystemRoot").unwrap_or_default());
    unsafe {
        let is_ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        ShellExecuteW(None, w!("open"), &HSTRING::from(address), None, &folder, SW_SHOWNORMAL);
        if is_ready {
            CoUninitialize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_of_other_programs_are_taken() {
        for (address, kind) in [("roblox-player:1+launchmode:play", "roblox-player"), ("ROBLOX://placeId=1", "roblox"), ("steam://run/1", "steam"), ("mailto:a@example.com", "mailto")] {
            assert_eq!(kind_of(address).as_deref(), Some(kind));
        }
        for address in ["https://example.com/a:b", "file:///C:/a.html", "about:blank", "chrome-extension://a/b", "blob:https://a/1", "tangerine://home", "data:text/html,a:b", "no address", "a b:c", ":", ""] {
            assert_eq!(kind_of(address), None, "{address}");
        }
        assert!(NEVER.iter().all(|kind| kind_of(&format!("{kind}:x")).is_some()));
    }

    #[test]
    fn sites_are_written_the_way_the_engine_keeps_them() {
        assert_eq!(site_of("https://www.roblox.com/games/1?a=b"), Some("https://www.roblox.com"));
        assert_eq!(site_of("http://localhost:8080"), Some("http://localhost:8080"));
        assert!(["about:blank", "file:///C:/a", "https://", ""].iter().all(|address| site_of(address).is_none()));
        assert!(can_be_kept("https://a.b") && !can_be_kept("http://a.b") && !can_be_kept(""));
    }

    #[test]
    fn an_address_cannot_smuggle_anything_in() {
        assert_eq!(harmless(r#"game:a" --evil "b\c"#), "game:a%22%20--evil%20%22b%5Cc");
        let usual = "roblox-player:1+launchmode:play+gameinfo:a_b-c+placelauncherurl:https%3A%2F%2Fwww.roblox.com%2F%3Fa%3D1&b=2";
        assert_eq!(harmless(usual), usual);
        assert_eq!(harmless("game:\u{e9}\n"), "game:%C3%A9%0A");
    }

    #[test]
    fn a_site_that_was_refused_waits_for_a_click() {
        let site = "https://refused.example";
        assert!(may_ask(site, false));
        refuse(site.into());
        assert!(!may_ask(site, false) && may_ask(site, true) && may_ask(site, false));
    }
}
