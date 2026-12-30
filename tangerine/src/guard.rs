//! Looks at everything that pages ask for, before it leaves the PC.

use crate::text::*;
use crate::{program_folder, shield_folder};
use cef::*;
use shield::{Pauses, Shield, Verdict};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, RwLock};

struct Guard {
    shield: RwLock<Option<Shield>>,
    pauses: Option<Pauses>,
    /// How much was kept away from the page that a tab shows.
    tabs: Mutex<HashMap<i32, u32>>,
    /// Harmful sites that somebody wanted to see anyway, until Tangerine closes.
    allowed: Mutex<Vec<String>>,
}

static GUARD: OnceLock<Guard> = OnceLock::new();

fn guard() -> &'static Guard {
    GUARD.get_or_init(|| {
        let _ = std::fs::create_dir_all(shield_folder());
        crate::lock::open_to_pages(&shield_folder());
        Guard { shield: RwLock::new(Shield::open(&shield_folder(), &program_folder())), pauses: Pauses::open(&shield_folder(), true), tabs: Mutex::default(), allowed: Mutex::default() }
    })
}

/// Opens the rules, and fetches newer ones in a program of its own, which hands back its memory afterwards.
pub fn prepare() {
    guard();
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(|| loop {
        let updated = std::env::current_exe().and_then(|own| std::process::Command::new(own).arg("--shield-update").status());
        if updated.is_ok_and(|status| status.success()) {
            let new = Shield::open(&shield_folder(), &program_folder());
            if let (true, Ok(mut shield)) = (new.is_some(), guard().shield.write()) {
                *shield = new;
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(6 * 60 * 60));
    });
}

pub fn total() -> u64 {
    guard().pauses.as_ref().map_or(0, Pauses::total)
}

pub fn allow(address: &str) {
    if let (Some(site), Ok(mut allowed)) = (shield::site(address), guard().allowed.lock()) {
        allowed.push(site.into());
    }
}

fn is_allowed(address: &str) -> bool {
    guard().allowed.lock().is_ok_and(|allowed| shield::site(address).is_some_and(|site| allowed.iter().any(|known| known == site)))
}

fn rests_on(address: &str) -> bool {
    guard().pauses.as_ref().is_some_and(|pauses| pauses.rests_on(address))
}

fn judge(address: &str, page: &str, kind: &str, method: &str) -> Verdict {
    let shield = guard().shield.read();
    shield.ok().and_then(|shield| Some(shield.as_ref()?.judge(address, page, kind, method))).unwrap_or(Verdict::Fine)
}

pub fn is_unwanted_window(address: &str, page: &str) -> bool {
    !rests_on(page) && !matches!(judge(address, page, "popup", "get"), Verdict::Fine | Verdict::Shorter(_))
}

pub fn forget(tab: i32) {
    if let Ok(mut tabs) = guard().tabs.lock() {
        tabs.remove(&tab);
    }
}

/// What the lists call the things a page can ask for.
fn kind_of(resource: ResourceType) -> &'static str {
    match resource {
        ResourceType::MAIN_FRAME | ResourceType::NAVIGATION_PRELOAD_MAIN_FRAME => "document",
        ResourceType::SUB_FRAME | ResourceType::NAVIGATION_PRELOAD_SUB_FRAME => "subdocument",
        ResourceType::STYLESHEET => "stylesheet",
        ResourceType::SCRIPT | ResourceType::WORKER | ResourceType::SHARED_WORKER | ResourceType::SERVICE_WORKER => "script",
        ResourceType::IMAGE | ResourceType::FAVICON => "image",
        ResourceType::FONT_RESOURCE => "font",
        ResourceType::OBJECT | ResourceType::PLUGIN_RESOURCE => "object",
        ResourceType::MEDIA => "media",
        ResourceType::XHR => "xmlhttprequest",
        ResourceType::PING | ResourceType::CSP_REPORT => "ping",
        _ => "other",
    }
}

/// The address of the page or frame that asks. A frame that is about to load has only its parent to go by.
fn asked_by(frame: Option<&mut Frame>, kind: &str, address: &str, initiator: Option<&CefString>) -> String {
    let is_page = |address: &String| address.starts_with("http");
    let of_frame = || {
        let frame = frame?;
        let mut asks = if kind == "subdocument" { frame.parent() } else { Some(frame.clone()) };
        while let Some(frame) = asks {
            let address = plain(&frame.url());
            if is_page(&address) {
                return Some(address);
            }
            asks = frame.parent();
        }
        None
    };
    if kind == "document" {
        return address.to_string();
    }
    of_frame().or_else(|| initiator.map(|initiator| initiator.to_string()).filter(is_page)).unwrap_or_default()
}

/// Whether an address belongs to another program, such as `roblox-player:`, and not to the engine or to Tangerine.
fn is_outside(address: &str) -> bool {
    const OWN: [&str; 12] = ["about", "blob", "data", "devtools", "file", "filesystem", "isolated-app", "javascript", "tangerine", "view-source", "ws", "wss"];
    address.split_once(':').is_some_and(|(kind, _)| {
        let kind = kind.to_ascii_lowercase();
        !kind.is_empty() && !kind.starts_with("http") && !kind.starts_with("chrome") && !OWN.contains(&kind.as_str())
    })
}

fn look_at(browser: Option<&mut Browser>, frame: Option<&mut Frame>, request: Option<&mut Request>, initiator: Option<&CefString>) -> Option<ResourceRequestHandler> {
    let request = request?;
    let (address, kind) = (plain(&request.url()), kind_of(request.resource_type()));
    if !address.starts_with("http") {
        return is_outside(&address).then(Outside::new);
    }
    let tab = browser.map(|browser| browser.identifier());
    if let (true, Some(tab), Ok(mut tabs)) = (kind == "document", tab, guard().tabs.lock()) {
        tabs.insert(tab, 0);
    }
    let page = asked_by(frame, kind, &address, initiator);
    // The page that somebody opened decides, not a frame somewhere in it.
    if rests_on(&page) || is_allowed(&page) {
        return None;
    }
    let verdict = judge(&address, &page, kind, &plain(&request.method()));
    if matches!(verdict, Verdict::Fine) {
        return None;
    }
    if let (Verdict::Blocked | Verdict::Replaced(_), Some(pauses)) = (&verdict, &guard().pauses) {
        pauses.count();
        if let (Some(tab), Ok(mut tabs)) = (tab, guard().tabs.lock()) {
            *tabs.entry(tab).or_default() += 1;
        }
    }
    Some(match verdict {
        Verdict::Blocked if kind == "document" => Answer::new(String::new(), Some(crate::home::warning(&address))),
        Verdict::Blocked => Answer::new(String::new(), None),
        Verdict::Replaced(data) => match Piece::read(&data) {
            Some(piece) => Answer::new(String::new(), Some(piece)),
            None => Answer::new(String::new(), None),
        },
        Verdict::Shorter(address) => Answer::new(address, None),
        Verdict::Fine => return None,
    })
}

/// Something to answer with instead of asking the server.
#[derive(Clone)]
pub struct Piece {
    kind: String,
    content: Vec<u8>,
}

impl Piece {
    pub fn new(kind: &str, content: impl Into<Vec<u8>>) -> Self {
        Self { kind: kind.into(), content: content.into() }
    }

    #[cfg(test)]
    pub fn content(&self) -> &[u8] {
        &self.content
    }

    fn read(data: &str) -> Option<Self> {
        let (kind, content) = data.strip_prefix("data:")?.split_once(',')?;
        let decoded = base64_decode(Some(&string(content)))?;
        let mut bytes = vec![0; decoded.size()];
        decoded.data(Some(&mut bytes), 0);
        Some(Self::new(kind.trim_end_matches(";base64"), bytes))
    }
}

wrap_resource_request_handler! {
    struct Answer {
        shorter: String,
        piece: Option<Piece>,
    }

    impl ResourceRequestHandler {
        fn on_before_resource_load(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, request: Option<&mut Request>, _callback: Option<&mut Callback>) -> ReturnValue {
            match request {
                Some(request) if !self.shorter.is_empty() => {
                    request.set_url(Some(&string(&self.shorter)));
                    ReturnValue::CONTINUE
                }
                _ if self.piece.is_some() => ReturnValue::CONTINUE,
                _ => ReturnValue::CANCEL,
            }
        }

        fn resource_handler(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _request: Option<&mut Request>) -> Option<ResourceHandler> {
            Some(Served::new(self.piece.clone()?, Cell::new(0)))
        }
    }
}

// For addresses that belong to other programs, such as a game's. Without this the engine drops them silently.
wrap_resource_request_handler! {
    struct Outside;

    impl ResourceRequestHandler {
        fn on_protocol_execution(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _request: Option<&mut Request>, allows: Option<&mut i32>) {
            if let Some(allows) = allows {
                *allows = 1;
            }
        }
    }
}

pub fn serve(piece: Piece) -> ResourceHandler {
    Served::new(piece, Cell::new(0))
}

wrap_resource_handler! {
    struct Served {
        piece: Piece,
        at: Cell<usize>,
    }

    impl ResourceHandler {
        fn open(&self, _request: Option<&mut Request>, now: Option<&mut i32>, _callback: Option<&mut Callback>) -> i32 {
            if let Some(now) = now {
                *now = 1;
            }
            1
        }

        fn response_headers(&self, response: Option<&mut Response>, length: Option<&mut i64>, _redirect: Option<&mut CefString>) {
            if let Some(response) = response {
                response.set_status(200);
                response.set_mime_type(Some(&string(&self.piece.kind)));
                response.set_charset(Some(&string("utf-8")));
                response.set_header_by_name(Some(&string("Access-Control-Allow-Origin")), Some(&string("*")), 1);
            }
            if let Some(length) = length {
                *length = self.piece.content.len() as i64;
            }
        }

        fn read(&self, to: *mut u8, most: i32, read: Option<&mut i32>, _callback: Option<&mut ResourceReadCallback>) -> i32 {
            let left = &self.piece.content[self.at.get()..];
            let part = left.len().min(most.max(0) as usize);
            unsafe { std::ptr::copy_nonoverlapping(left.as_ptr(), to, part) };
            self.at.set(self.at.get() + part);
            if let Some(read) = read {
                *read = part as i32;
            }
            (part > 0) as i32
        }
    }
}

pub fn requests() -> RequestHandler {
    Requests::new()
}

wrap_request_handler! {
    struct Requests;

    impl RequestHandler {
        fn on_before_browse(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, request: Option<&mut Request>, by_hand: i32, _is_redirect: i32) -> i32 {
            let address = request.as_deref().map(|request| plain(&request.url())).unwrap_or_default();
            (crate::outside::takes(browser, frame.as_deref(), &address, by_hand != 0) || crate::names::stops(frame, request)) as i32
        }

        fn resource_request_handler(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _navigation: i32,
            _download: i32,
            initiator: Option<&CefString>,
            _strict: Option<&mut i32>,
        ) -> Option<ResourceRequestHandler> {
            look_at(browser, frame, request, initiator)
        }
    }
}

pub fn context() -> RequestContextHandler {
    Context::new()
}

wrap_request_context_handler! {
    struct Context;

    impl RequestContextHandler {
        fn resource_request_handler(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _navigation: i32,
            _download: i32,
            initiator: Option<&CefString>,
            _strict: Option<&mut i32>,
        ) -> Option<ResourceRequestHandler> {
            // Requests of tabs were looked at before they get here.
            if browser.is_some() {
                return None;
            }
            look_at(browser, frame, request, initiator)
        }
    }
}

const REST: i32 = 26_600;

pub fn menu() -> ContextMenuHandler {
    Menu::new()
}

wrap_context_menu_handler! {
    struct Menu;

    impl ContextMenuHandler {
        fn on_before_context_menu(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _params: Option<&mut ContextMenuParams>, model: Option<&mut MenuModel>) {
            let (Some(browser), Some(model)) = (browser, model) else { return };
            let address = browser.main_frame().map(|frame| plain(&frame.url())).unwrap_or_default();
            if !address.starts_with("http") {
                return;
            }
            let blocked = guard().tabs.lock().ok().and_then(|tabs| tabs.get(&browser.identifier()).copied()).unwrap_or(0);
            let label = if rests_on(&address) { "Turn the shield on for this site".to_string() } else { format!("Turn the shield off for this site ({blocked} blocked)") };
            model.add_separator();
            model.add_item(REST, Some(&string(label)));
        }

        fn on_context_menu_command(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _params: Option<&mut ContextMenuParams>, command: i32, _flags: EventFlags) -> i32 {
            let (Some(browser), Some(pauses), REST) = (browser, &guard().pauses, command) else { return 0 };
            let address = browser.main_frame().map(|frame| plain(&frame.url())).unwrap_or_default();
            pauses.rest(&address, !pauses.rests_on(&address));
            browser.reload();
            1
        }
    }
}
