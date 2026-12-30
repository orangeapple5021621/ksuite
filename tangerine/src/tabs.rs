//! All open tabs, and what happens when somebody opens a link while Tangerine runs already.

use crate::text::*;
use crate::{again, bring, guard, loading, motion};
use again::Begin;
use cef::*;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::*;

const NEW_TAB: i32 = 34_014;
const NEW_PRIVATE_WINDOW: i32 = 34_001;
const PRIVATE: &str = "--incognito";

#[derive(Default)]
struct Tabs {
    open: Vec<Browser>,
    /// What the next new tab is for.
    wanted: Vec<String>,
    /// These follow the first page.
    next: Vec<String>,
    started: bool,
    /// A private window can only be opened from another one, which leaves as soon as the private one is there.
    helper: Option<Browser>,
    /// The first tab is only there for the tabs of last time to come back, and leaves as well.
    awaits: bool,
    /// What the start that is being served asked for.
    asked: Vec<String>,
}

/// A window that was not only there to open a private one has been used since Tangerine started.
static USED: AtomicBool = AtomicBool::new(false);
static HELPED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static TABS: RefCell<Tabs> = RefCell::default();
}

/// The address among the words that a program was started with. Everything after `--single-argument` belongs
/// to it, spaces included.
pub fn wanted(words: impl Iterator<Item = String>) -> Option<String> {
    let words: Vec<String> = words.collect();
    let single = words.iter().position(|word| word == "--single-argument").map(|at| words[at + 1..].join(" "));
    let address = single.or_else(|| words.into_iter().find(|word| !word.starts_with('-'))).filter(|address| !address.is_empty())?;
    match address.strip_prefix("microsoft-edge:") {
        Some(link) => meant_for_edge(link),
        None => Some(address),
    }
}

/// Windows wraps links that it wants to see in Edge: `https://a.example` or `?url=https%3A%2F%2Fa.example&more`.
/// Any page may offer such a link, so only pages are opened through it.
fn meant_for_edge(link: &str) -> Option<String> {
    let given = link.split(['?', '&']).skip(1).find_map(|part| part.strip_prefix("url="));
    let address = if link.starts_with("http") { link.to_string() } else { decoded(given?) };
    (address.starts_with("https://") || address.starts_with("http://")).then_some(address)
}

fn decoded(text: &str) -> String {
    let (bytes, mut out, mut at) = (text.as_bytes(), Vec::with_capacity(text.len()), 0);
    while at < bytes.len() {
        let hidden = (bytes[at] == b'%').then(|| text.get(at + 1..at + 3)).flatten().and_then(|digits| u8::from_str_radix(digits, 16).ok());
        out.push(hidden.unwrap_or(bytes[at]));
        at += if hidden.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn window_of(browser: &Browser) -> Option<HWND> {
    let window = HWND(browser.host()?.window_handle().0.cast());
    let top = unsafe { GetAncestor(window, GA_ROOT) };
    (!top.is_invalid()).then_some(top)
}

/// Tells the taskbar whose window this is. Otherwise it would sit with those of other Chromiums, and
/// pinning it would pin the engine's starter.
fn introduce(window: HWND) -> windows::core::Result<()> {
    let own = std::env::current_exe().unwrap_or_default();
    let own = own.to_string_lossy();
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(window)?;
        let tell = |key, text: &str| store.SetValue(key, &PROPVARIANT::from(text));
        tell(&PKEY_AppUserModel_RelaunchCommand, &format!("\"{own}\""))?;
        tell(&PKEY_AppUserModel_RelaunchDisplayNameResource, "Tangerine")?;
        tell(&PKEY_AppUserModel_RelaunchIconResource, &format!("{own},0"))?;
        tell(&PKEY_AppUserModel_ID, "KSuite.Tangerine")
    }
}

/// Private windows have no folder to keep things in.
fn is_private(tab: &Browser) -> bool {
    tab.host().and_then(|host| host.request_context()).is_some_and(|context| plain(&context.cache_path()).is_empty())
}

/// A tab in the window that was used last. What other programs open has no place among private tabs.
fn last_used() -> Option<(Browser, HWND)> {
    let open = TABS.with_borrow(|tabs| tabs.open.clone());
    let windows: Vec<_> = open.into_iter().filter(|tab| !is_private(tab)).filter_map(|tab| Some((window_of(&tab)?, tab))).collect();
    let mut window = unsafe { GetTopWindow(None).ok()? };
    loop {
        if let Some((_, tab)) = windows.iter().find(|(known, _)| *known == window) {
            return Some((tab.clone(), window));
        }
        window = unsafe { GetWindow(window, GW_HWNDNEXT).ok()? };
    }
}

/// Opens `address` next to the other tabs. Without a window there is nothing next to it.
fn open(address: String) -> bool {
    let Some((tab, window)) = last_used() else { return false };
    let Some(host) = tab.host() else { return false };
    TABS.with_borrow_mut(|tabs| tabs.wanted.push(address));
    host.execute_chrome_command(NEW_TAB, WindowOpenDisposition::NEW_FOREGROUND_TAB);
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
    }
    true
}

/// Opens these too, as soon as there is a window.
pub fn add(addresses: Vec<String>) {
    TABS.with_borrow_mut(|tabs| tabs.next = addresses);
}

/// What is open, without the private tabs.
pub fn addresses() -> Vec<String> {
    let open = TABS.with_borrow(|tabs| tabs.open.clone());
    open.iter().filter(|tab| !is_private(tab)).filter_map(|tab| Some(plain(&tab.main_frame()?.url()))).filter(|address| !address.is_empty() && !address.starts_with("chrome://newtab") && address != crate::home::ADDRESS).collect()
}

/// The part of every tab that takes orders.
pub fn hosts() -> Vec<BrowserHost> {
    TABS.with_borrow(|tabs| tabs.open.iter().filter_map(Browser::host).collect())
}

pub fn is_empty() -> bool {
    TABS.with_borrow(|tabs| tabs.open.is_empty())
}

pub fn close_all() {
    let open = TABS.with_borrow(|tabs| tabs.open.clone());
    open.iter().filter_map(|tab| tab.host()).for_each(|host| host.close_browser(1));
}

/// Opens a window for the tabs of last time to come back into.
fn await_old(client: Option<&mut Client>) {
    TABS.with_borrow_mut(|tabs| tabs.awaits = true);
    open_window(None, client);
}

/// Opens a window of its own.
fn open_window(address: Option<String>, client: Option<&mut Client>) {
    let info = WindowInfo { runtime_style: RuntimeStyle::CHROME, ..Default::default() }.set_as_popup(Default::default(), "Tangerine");
    let address = address.unwrap_or("chrome://newtab".into());
    browser_host_create_browser(Some(&info), client, Some(&string(address)), Some(&BrowserSettings::default()), None, None);
}

/// The first window since nothing was open: with the tabs of last time, the pages somebody wants to begin with,
/// or what was brought along from another browser, and with what these words ask for.
pub fn begin(words: Vec<String>, client: Option<&mut Client>) {
    let is_private = words.iter().any(|word| word == PRIVATE);
    if is_private && !USED.load(Relaxed) {
        again::keep_old();
    }
    TABS.with_borrow_mut(|tabs| *tabs = Tabs { asked: words.clone(), ..Default::default() });
    if is_private {
        return open_window(None, client);
    }
    let begin = request_context_get_global_context().map_or(Begin::NewTab, |profile| again::begin(&profile));
    let asked = wanted(words.into_iter());
    let mut first = bring::next();
    match begin {
        Begin::Again if first.is_empty() => {
            again::settle();
            if asked.is_none() {
                return await_old(client);
            }
        }
        Begin::With(pages) if first.is_empty() => first = pages,
        _ => {}
    }
    let mut all = first.into_iter().chain(asked);
    open_window(all.next(), client);
    add(all.collect());
}

/// Tangerine was started again with these words while it has windows. The engine would answer with a window that
/// asks to become the default browser, so it is not left to it.
pub fn relaunched(words: Vec<String>, client: Option<&mut Client>) {
    if words.iter().any(|word| word == PRIVATE) {
        if let Some(host) = last_used().and_then(|(tab, _)| tab.host()) {
            host.execute_chrome_command(NEW_PRIVATE_WINDOW, WindowOpenDisposition::NEW_WINDOW);
        }
        return;
    }
    let wanted = wanted(words.into_iter());
    if wanted.clone().is_none_or(|address| !open(address)) {
        open_window(wanted, client);
    }
}

/// Whether the window that is opened first is to leave nothing behind.
fn starts_private() -> bool {
    TABS.with_borrow(|tabs| tabs.asked.iter().any(|word| word == PRIVATE))
}

/// Whether the only windows of the profile were there to open private ones, so that they left a list without tabs.
pub fn only_helped() -> bool {
    HELPED.load(Relaxed) && !USED.load(Relaxed)
}

/// What a program was started with, without its own name.
pub fn words(line: &str) -> Vec<String> {
    split(line).into_iter().skip(1).collect()
}

/// The words of a command line. Only spaces outside of quotes separate them.
fn split(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted) = (Vec::new(), String::new(), false);
    for letter in line.chars() {
        match letter {
            '"' => quoted = !quoted,
            ' ' if !quoted => words.push(std::mem::take(&mut word)),
            _ => word.push(letter),
        }
    }
    words.push(word);
    words.retain(|word| !word.is_empty());
    words
}

pub fn load() -> LoadHandler {
    Load::new()
}

wrap_load_handler! {
    struct Load;

    impl LoadHandler {
        fn on_load_start(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _transition: TransitionType) {
            loading::has_page();
            motion::has_page();
            // Before its first page a window takes no commands.
            let (is_helper, awaits) = TABS.with_borrow(|tabs| (tabs.helper.as_ref().zip(browser.as_ref()).is_some_and(|(helper, browser)| helper.identifier() == browser.identifier()), tabs.awaits));
            let Some(host) = browser.and_then(|browser| browser.host()) else { return };
            if is_helper && awaits {
                // Nothing has come back, so it stays.
                TABS.with_borrow_mut(|tabs| tabs.helper = None);
            } else if is_helper {
                host.execute_chrome_command(NEW_PRIVATE_WINDOW, WindowOpenDisposition::NEW_WINDOW);
                return;
            }
            again::settle();
            for address in TABS.with_borrow_mut(|tabs| std::mem::take(&mut tabs.next)) {
                TABS.with_borrow_mut(|tabs| tabs.wanted.push(address));
                host.execute_chrome_command(NEW_TAB, WindowOpenDisposition::NEW_FOREGROUND_TAB);
            }
        }
    }
}

pub fn life() -> LifeSpanHandler {
    Life::new()
}

wrap_life_span_handler! {
    struct Life;

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _id: i32,
            address: Option<&CefString>,
            _name: Option<&CefString>,
            _place: WindowOpenDisposition,
            by_hand: i32,
            _features: Option<&PopupFeatures>,
            _window: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra: Option<&mut Option<DictionaryValue>>,
            _no_script: Option<&mut i32>,
        ) -> i32 {
            let address = address.map(|address| address.to_string()).unwrap_or_default();
            let from = frame.as_deref().map(|frame| plain(&frame.url())).unwrap_or_default();
            // A window for another program's address would stay empty.
            let is_unwanted = crate::outside::takes(browser, frame.as_deref(), &address, by_hand != 0) || guard::is_unwanted_window(&address, &from);
            (is_unwanted || from.starts_with("http") && address.starts_with("tangerine:")) as i32
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            if let Some(window) = window_of(browser) {
                loading::has_window(window.0 as isize);
                let _ = introduce(window);
            }
            let is_private = starts_private();
            let is_helper = TABS.with_borrow_mut(|tabs| {
                tabs.open.push(browser.clone());
                !std::mem::replace(&mut tabs.started, true) && (is_private || tabs.awaits)
            });
            if is_helper {
                HELPED.fetch_or(is_private, Relaxed);
                TABS.with_borrow_mut(|tabs| {
                    tabs.wanted.extend(self::wanted(tabs.asked.clone().into_iter()));
                    tabs.helper = Some(browser.clone());
                });
                return;
            }
            USED.fetch_or(!self::is_private(browser), Relaxed);
            let (helper, wanted) = TABS.with_borrow_mut(|tabs| (tabs.helper.take(), tabs.wanted.pop()));
            if let Some(host) = helper.and_then(|helper| helper.host()) {
                host.close_browser(1);
            }
            if let (Some(address), Some(frame)) = (wanted, browser.main_frame()) {
                frame.load_url(Some(&string(address)));
            }
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            guard::forget(browser.identifier());
            let left = TABS.with_borrow_mut(|tabs| {
                tabs.open.retain(|tab| tab.identifier() != browser.identifier());
                tabs.open.len()
            });
            if left == 0 {
                again::had_windows(USED.load(Relaxed));
                crate::leave_if_empty();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_is_found_among_the_words() {
        let of = |line: &str| wanted(split(line).into_iter().skip(1));
        assert_eq!(of(r#""C:\K Suite\Tangerine.exe" --single-argument https://a.example/x y"#).as_deref(), Some("https://a.example/x y"));
        assert_eq!(of(r#""C:\K Suite\Tangerine.exe" --profile-directory=Default "C:\My page.html""#).as_deref(), Some(r"C:\My page.html"));
        assert_eq!(of("Tangerine.exe --new-window"), None);
    }

    #[test]
    fn links_for_edge_are_unwrapped() {
        let of = |link: &str| wanted(["--single-argument".into(), format!("microsoft-edge:{link}")].into_iter());
        assert_eq!(of("https://a.example/?q=1&url=x").as_deref(), Some("https://a.example/?q=1&url=x"));
        assert_eq!(of("///?launchContext1=help&url=https%3A%2F%2Fa.example%2Fb%3Fc%3D%C3%A4").as_deref(), Some("https://a.example/b?c=ä"));
        assert_eq!(of("?url=http%3a%2f%2fa.example&more=1").as_deref(), Some("http://a.example"));
        for bad in ["", "file:///C:/secret.txt", "?url=javascript%3Aalert(1)", "?url=C%3A%5Ca.exe", "?url=%", "?url=%zz%é"] {
            assert_eq!(of(bad), None, "{bad}");
        }
    }
}
