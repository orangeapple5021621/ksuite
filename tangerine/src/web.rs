//! Discord's own app inside the window of Kcord, for accounts that Discord only lets in there. Nothing about it is
//! disguised: it is Discord's page in a browser, in the colours that Kcord wants. Tangerine shows it as one more page
//! beside its own windows, so that one engine does for both. The page keeps its sign-in in a folder of its own, tells
//! Kcord about messages and calls, and doesn't let out the page's reports about people.

use crate::door::discord;
use crate::text::*;
use crate::{home_folder, page, rest};
use cef::*;
use std::cell::RefCell;
use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_F4;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindowVisible};

/// The window of Kcord that the page is to appear in.
const ASKED: &str = "--discord=";
/// The name of the two pipes that lead to Kcord.
const LINE: &str = "--line=";
/// The folder of the sign-in, beside the browser's own.
const PROFILE: &str = "Kcord";
const BLANK: &str = "about:blank";
/// Reload, larger, as it was and smaller are the only commands of a browser that make sense here.
const COMMANDS: [i32; 5] = [33002, 33007, 38001, 38002, 38003];
/// What the script in the page may say. Everything else Kcord hears from the browser itself.
const WORDS: [&str; 6] = ["shown", "colour", "light", "notice", "calm", "quiet"];
/// After this many thousandths of a second without a key or the pointer, the page counts as left alone.
const UNTOUCHED: u32 = 30_000;
/// The engine's setting for drawing less often, and what it is called when that is always wanted.
const SAVER: &str = "performance_tuning.battery_saver_mode.state";
const ALWAYS: i32 = 3;
/// This long the engine may take to throw away what a sign-in kept.
const FORGETTING: i64 = 3000;
/// Offers to fill something in open in a small window of their own, and the engine falls over when the page under
/// one of them goes away. Discord's sign-in asks for such an offer by itself, so here there are none.
const NO_OFFERS: [&str; 4] = ["credentials_enable_service", "credentials_enable_autosignin", "autofill.profile_enabled", "autofill.credit_card_enabled"];
/// The server may not act for the browser with what it learns from the pipe.
const ONLY_KNOW: u32 = 0x0001_0000;
/// Hands notifications to Kcord, puts its colours on, tells the colour of the page's upper edge, when there is something to
/// see, when nobody would notice fewer pictures a second, and when nobody has touched it for a while.
const SCRIPT: &str = r"(() => {
    if (window.kcord) return;
    const say = console.debug.bind(console), tell = words => say('MARK' + words);
    const open = new Map();
    let count = 0;
    class Notice extends EventTarget {
        static permission = 'granted';
        static maxActions = 0;
        static requestPermission(then) {
            then?.('granted');
            return Promise.resolve('granted');
        }
        constructor(title, { body = '', tag = '', icon = '', data = null, silent = false } = {}) {
            super();
            Object.assign(this, { title: String(title), body: String(body), tag, icon, data, silent, onclick: null, onshow: null, onclose: null, onerror: null });
            const id = ++count;
            this.close = () => open.delete(id) && happen(this, 'close');
            open.set(id, this);
            if (open.size > 30) open.delete(open.keys().next().value);
            tell('notice ' + JSON.stringify([id, this.title.slice(0, 200), this.body.slice(0, 400)]));
            setTimeout(() => happen(this, 'show'));
        }
    }
    const happen = (notice, what) => {
        const event = new Event(what);
        notice['on' + what]?.call(notice, event);
        notice.dispatchEvent(event);
    };
    Object.defineProperty(Notice, 'name', { value: 'Notification' });
    window.Notification = Notice;
    const worn = new CSSStyleSheet();
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, worn];
    window.kcord = {
        click: id => open.has(id) && happen(open.get(id), 'click'),
        wear: style => {
            worn.replaceSync(style);
            setTimeout(look, 50);
        },
    };

    const pen = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true });
    let known, wasLight;
    const look = () => {
        const isLight = document.documentElement.classList.contains('theme-light');
        if (isLight !== wasLight) tell('light ' + +(wasLight = isLight));
        for (let part = document.elementFromPoint(innerWidth / 2, 2); part; part = part.parentElement) {
            pen.clearRect(0, 0, 1, 1);
            pen.fillStyle = getComputedStyle(part).backgroundColor;
            pen.fillRect(0, 0, 1, 1);
            const [r, g, b, a] = pen.getImageData(0, 0, 1, 1).data;
            if (a < 255) continue;
            const colour = r << 16 | g << 8 | b;
            if (colour !== known) tell('colour ' + (known = colour));
            return;
        }
    };
    let looks = 40, isShown = false;
    const soon = setInterval(() => {
        look();
        if (!isShown && document.querySelector('input, nav')) {
            isShown = true;
            tell('shown');
        }
        if (!--looks) clearInterval(soon);
    }, 250);
    const root = document.documentElement;
    new MutationObserver(() => setTimeout(look, 150)).observe(root, { attributes: true });

    let wasCalm, isPointed = false;
    const calm = isCalm => isCalm === wasCalm || tell('calm ' + +(wasCalm = isCalm));
    const watches = () => [...document.querySelectorAll('video')].some(film => !film.paused && film.clientWidth > 400);
    setInterval(() => calm(!isPointed && !document.hasFocus() && !watches()), 3000);
    root.addEventListener('pointerenter', () => calm(!(isPointed = true)));
    root.addEventListener('pointerleave', () => isPointed = false);
    addEventListener('focus', () => calm(false));

    let touched = Date.now(), wasQuiet = false;
    const quiet = isQuiet => isQuiet === wasQuiet || tell('quiet ' + +(wasQuiet = isQuiet));
    const touch = () => {
        touched = Date.now();
        quiet(false);
    };
    for (const what of ['pointermove', 'pointerdown', 'keydown', 'wheel']) addEventListener(what, touch, { capture: true, passive: true });
    setInterval(() => quiet(Date.now() - touched > UNTOUCHED), 5000);
})()";

/// What the script says begins with this. It is another one every time, so that pages inside the page, which
/// anybody can put there, can't imitate it.
fn mark() -> &'static str {
    static MARK: OnceLock<String> = OnceLock::new();
    MARK.get_or_init(|| [(); 2].map(|()| format!("{:016x}", RandomState::new().build_hasher().finish())).concat())
}

/// What the script said to Kcord, if this is from it.
fn heard(line: &str) -> Option<&str> {
    line.strip_prefix(mark()).filter(|words| WORDS.contains(&words.split(' ').next().unwrap_or_default()))
}

/// The way to one Kcord. Whatever the page has to say goes through it.
struct Line {
    id: u32,
    to: Mutex<Option<File>>,
}

impl Line {
    fn tell(&self, what: &str) {
        let Ok(mut to) = self.to.lock() else { return };
        if to.as_mut().is_some_and(|to| to.write_all(format!("{what}\n").as_bytes()).is_err()) {
            *to = None;
            // Without Kcord there is nobody left to show it to.
            post_task(ThreadId::UI, Some(&mut Order::new(self.id, "quit".into())));
        }
    }

    /// Links lead to the person's browser. Kcord looks at them once more.
    fn lead_out(&self, address: &str) {
        if address.starts_with("https://") || address.starts_with("http://") {
            self.tell(&format!("open {}", address.replace(['\n', '\r'], "")));
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Forgets {
    #[default]
    Nothing,
    /// Before the page loads, because it was asked for while the browser held the folder.
    First,
    /// And then the page closes.
    Last,
}

/// One page of Kcord's.
#[derive(Default)]
struct Guest {
    parent: isize,
    browser: Option<Browser>,
    /// The colours that Kcord wants, for every page that is loaded.
    worn: String,
    forgets: Forgets,
    /// What the engine was told to throw away and has not answered yet.
    clears: Vec<i32>,
    watch: Option<Registration>,
}

thread_local! {
    /// Only the main thread deals with them. A page that is leaving and the one after it can be there together.
    static GUESTS: RefCell<HashMap<u32, Guest>> = RefCell::default();
    /// Where the sign-in is kept, and whether it is ready.
    static KEPT: RefCell<Option<(RequestContext, bool)>> = const { RefCell::new(None) };
    static WAITING: RefCell<Vec<Arc<Line>>> = const { RefCell::new(Vec::new()) };
}

static LINES: AtomicU32 = AtomicU32::new(1);
/// The window of the newest page.
static VIEW: AtomicIsize = AtomicIsize::new(0);
static CALLS: AtomicBool = AtomicBool::new(false);
/// The page says that nobody would notice fewer pictures a second.
static WANTS_CALM: AtomicBool = AtomicBool::new(false);
static IS_CALM: AtomicBool = AtomicBool::new(false);
static SETTLES: AtomicBool = AtomicBool::new(false);

/// What Kcord asked for.
pub struct Asked {
    parent: isize,
    line: String,
}

/// Whether these words of a start ask for Kcord's page.
pub fn asked(words: &[String]) -> Option<Asked> {
    let value = |name: &str| words.iter().find_map(|word| word.strip_prefix(name));
    let (parent, line) = (value(ASKED)?.parse().ok()?, value(LINE)?);
    let is_plain = !line.is_empty() && line.bytes().all(|letter| letter.is_ascii_alphanumeric() || letter == b'-');
    is_plain.then(|| Asked { parent, line: line.into() })
}

/// Whether these words are about Kcord's page at all, even if nothing can come of them.
pub fn is_meant(words: &[String]) -> bool {
    words.iter().any(|word| word.starts_with(ASKED))
}

pub fn is_open() -> bool {
    GUESTS.with_borrow(|guests| !guests.is_empty())
}

/// Closes Kcord's page for the engine to end. Kcord asks for it again by itself.
pub fn close_all() {
    let open: Vec<u32> = GUESTS.with_borrow(|guests| guests.keys().copied().collect());
    open.into_iter().for_each(|id| _ = post_task(ThreadId::UI, Some(&mut Order::new(id, "quit".into()))));
}

/// Whether somebody looks at the page or talks through it, so that it needs what it has.
pub fn is_awake() -> bool {
    CALLS.load(Relaxed) || unsafe { IsWindowVisible(HWND(VIEW.load(Relaxed) as *mut _)) }.as_bool()
}

fn folder() -> PathBuf {
    home_folder().join("User Data").join(PROFILE)
}

/// Whether the browser would open in Kcord's folder: named in what it was started with, or noted as the last one used.
pub fn would_open_here(named: &str) -> bool {
    named == PROFILE || named.is_empty() && std::fs::read(home_folder().join("User Data").join("Local State")).is_ok_and(|state| was_last(&state))
}

fn was_last(state: &[u8]) -> bool {
    let state: serde_json::Value = serde_json::from_slice(state).unwrap_or_default();
    let (last, active) = (&state["profile"]["last_used"], state["profile"]["last_active_profiles"].as_array());
    last == PROFILE || active.is_some_and(|all| all.iter().any(|one| one == PROFILE))
}

/// Kcord leaves this when a sign-in is to be forgotten and it couldn't take the folder away itself.
fn wish() -> PathBuf {
    home_folder().join("Kcord forgets")
}

/// Takes the folder of a forgotten sign-in away. Only before the engine runs.
pub fn forget_if_asked() {
    if wish().exists() && (std::fs::remove_dir_all(folder()).is_ok() || !folder().exists()) {
        let _ = std::fs::remove_file(wish());
    }
}

/// The pipes that Kcord made, if they and the window belong to the same program.
fn connect(asked: &Asked) -> Option<(File, File)> {
    let pipe = |end: &str| format!(r"\\.\pipe\{}.{end}", asked.line);
    let to = OpenOptions::new().write(true).security_qos_flags(ONLY_KNOW).open(pipe("words")).ok()?;
    let from = OpenOptions::new().read(true).security_qos_flags(ONLY_KNOW).open(pipe("orders")).ok()?;
    let (mut server, mut owner) = (0, 0);
    unsafe {
        let _ = GetNamedPipeServerProcessId(HANDLE(to.as_raw_handle()), &mut server);
        GetWindowThreadProcessId(HWND(asked.parent as *mut _), Some(&mut owner));
    }
    (server != 0 && server == owner).then_some((to, from))
}

/// Shows Discord's app in the window that asked for it.
pub fn open(asked: Asked) {
    let Some((to, from)) = connect(&asked) else { return crate::leave_if_empty() };
    let line = Arc::new(Line { id: LINES.fetch_add(1, Relaxed), to: Mutex::new(Some(to)) });
    let id = line.id;
    std::thread::spawn(move || {
        BufReader::new(from).lines().map_while(Result::ok).for_each(|words| _ = post_task(ThreadId::UI, Some(&mut Order::new(id, words))));
        post_task(ThreadId::UI, Some(&mut Order::new(id, "quit".into())));
    });
    let forgets = if wish().exists() { Forgets::First } else { Forgets::Nothing };
    GUESTS.with_borrow_mut(|guests| guests.insert(id, Guest { parent: asked.parent, forgets, ..Default::default() }));
    match KEPT.with_borrow(Clone::clone) {
        Some((kept, true)) => show(&line, kept),
        Some(_) => WAITING.with_borrow_mut(|waiting| waiting.push(line)),
        None => {
            WAITING.with_borrow_mut(|waiting| waiting.push(line));
            let about = RequestContextSettings { cache_path: string(folder().to_string_lossy()), ..Default::default() };
            KEPT.set(request_context_create_context(Some(&about), Some(&mut Ready::new())).map(|kept| (kept, false)));
        }
    }
}

wrap_request_context_handler! {
    struct Ready;

    impl RequestContextHandler {
        fn on_request_context_initialized(&self, kept: Option<&mut RequestContext>) {
            let Some(kept) = kept else { return };
            permit(kept);
            let set = |name: &str, to: &dyn Fn(&Value)| {
                if let Some(mut value) = value_create() {
                    to(&value);
                    kept.set_preference(Some(&string(name)), Some(&mut value), Some(&mut string(" ")));
                }
            };
            NO_OFFERS.iter().for_each(|offer| set(offer, &|no| _ = no.set_bool(0)));
            // The browser lists its folders by name, and this one would be "Person 1".
            set("profile.name", &|name| _ = name.set_string(Some(&string(PROFILE))));
            kept.set_chrome_color_scheme(if kit::theme::is_dark() { ColorVariant::DARK } else { ColorVariant::LIGHT }, 0);
            KEPT.set(Some((kept.clone(), true)));
            WAITING.take().iter().for_each(|line| show(line, kept.clone()));
        }
    }
}

/// Light or dark like the rest of the suite.
pub fn follow(look: ColorVariant) {
    if let Some((kept, true)) = KEPT.with_borrow(Clone::clone) {
        kept.set_chrome_color_scheme(look, 0);
    }
}

fn show(line: &Arc<Line>, mut kept: RequestContext) {
    let Some((parent, forgets)) = GUESTS.with_borrow(|guests| guests.get(&line.id).map(|guest| (guest.parent, guest.forgets))) else { return };
    // Kcord gives it its place. Until then it is too small to be seen.
    let info = WindowInfo { runtime_style: RuntimeStyle::CHROME, ..Default::default() }.set_as_child(sys::HWND(parent as *mut _), &Rect { x: 0, y: 0, width: 1, height: 1 });
    let rules = BrowserSettings { chrome_status_bubble: State::DISABLED, ..Default::default() };
    // Tells the page's process that the shield has nothing to do here.
    let mut mark = dictionary_value_create();
    if let Some(mark) = &mark {
        mark.set_bool(Some(&string(page::GUEST)), 1);
    }
    let address = if forgets == Forgets::First { BLANK.into() } else { home() };
    if browser_host_create_browser(Some(&info), Some(&mut Visitor::new(line.clone())), Some(&string(address)), Some(&rules), mark.as_mut(), Some(&mut kept)) != 1 {
        gone(line.id);
    }
}

fn home() -> String {
    format!("{}app", discord())
}

/// A page is no more. Without any other and without a window, Tangerine has nothing left to do.
fn gone(id: u32) {
    let is_last = GUESTS.with_borrow_mut(|guests| guests.remove(&id).is_some() && guests.is_empty());
    if is_last {
        CALLS.store(false, Relaxed);
        calm(false);
    }
    crate::leave_if_empty();
}

fn is_home(address: &str) -> bool {
    address.starts_with(&discord())
}

/// Reports on what people do and on errors. The page works the same without them.
fn is_report(address: &str) -> bool {
    let host = address.split("://").nth(1).unwrap_or_default().split(['/', '?', '#', ':']).next().unwrap_or_default();
    let Some(path) = address.strip_prefix(&discord()) else { return host == "sentry.io" || host.ends_with(".sentry.io") };
    let what = path.strip_prefix("api/").and_then(|path| path.split(['/', '?']).nth(1)).unwrap_or_default();
    path.starts_with("error-reporting-proxy/") || ["science", "track", "metrics"].contains(&what)
}

/// Where a file is saved: with the other downloads, and never over something else.
fn place_for(name: &str) -> Option<PathBuf> {
    let folder = unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let folder = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        PathBuf::from(folder?)
    };
    let name = Path::new(name).file_name()?.to_string_lossy().into_owned();
    let (stem, end) = name.rfind('.').filter(|at| *at > 0).map_or((name.as_str(), ""), |at| name.split_at(at));
    (0..1000).map(|i| folder.join(if i == 0 { name.clone() } else { format!("{stem} ({i}){end}") })).find(|path| !path.exists())
}

/// Puts Kcord's colours on. Whatever could end the text in the script isn't let in.
fn wear(frame: &Frame, style: &str) {
    if style.chars().all(|c| c.is_ascii_alphanumeric() || " -:;{}(),.%*/".contains(c)) {
        frame.execute_java_script(Some(&string(format!("window.kcord?.wear('{style}')"))), None, 0);
    }
}

fn saver_note() -> PathBuf {
    home_folder().join("User Data").join("Tangerine calm")
}

/// Draws thirty pictures a second instead of as many as the screen can show, or goes back to what was set before.
/// That is written down, because the engine keeps the setting and the last time may have ended with it on.
fn draw_less(on: bool) {
    let (Some(program), Some(mut value), name) = (preference_manager_get_global(), value_create(), string(SAVER)) else { return };
    let before = if on {
        let before = program.preference(Some(&name)).map_or(0, |before| before.int());
        std::fs::write(saver_note(), before.to_string()).ok().map(|()| ALWAYS)
    } else {
        let before = std::fs::read_to_string(saver_note()).ok().and_then(|before| before.trim().parse().ok());
        let _ = std::fs::remove_file(saver_note());
        before
    };
    if let Some(state) = before {
        value.set_int(state);
        program.set_preference(Some(&name), Some(&mut value), Some(&mut string(" ")));
    }
}

/// Ends what an earlier Tangerine may have left on.
pub fn wake() {
    draw_less(false);
}

fn calm(wants: bool) {
    WANTS_CALM.store(wants, Relaxed);
    settle();
}

/// The setting is one for the whole engine, so the browser's windows have a say: while one of them can be seen,
/// everything is drawn as often as usual.
fn settle() {
    let wants = WANTS_CALM.load(Relaxed);
    let on = wants && !rest::is_seen();
    if IS_CALM.swap(on, Relaxed) != on {
        draw_less(on);
    }
    if wants && !SETTLES.swap(true, Relaxed) {
        post_delayed_task(ThreadId::UI, Some(&mut Settle::new()), 1000);
    }
}

wrap_task! {
    struct Settle;

    impl Task {
        fn execute(&self) {
            SETTLES.store(false, Relaxed);
            settle();
        }
    }
}

/// Counts as a click of the person, so that calls ring and messages sound before anybody has touched the page.
fn let_sound(host: &BrowserHost) {
    let Some(mut about) = dictionary_value_create() else { return };
    about.set_string(Some(&string("expression")), Some(&string("0")));
    about.set_bool(Some(&string("userGesture")), 1);
    host.execute_dev_tools_method(0, Some(&string("Runtime.evaluate")), Some(&mut about));
}

/// Presses a key together with Ctrl and Shift, as if somebody had done it in the page.
fn press(host: &BrowserHost, key: char) {
    const CTRL_AND_SHIFT: i32 = 2 | 8;
    for how in ["rawKeyDown", "keyUp"] {
        let Some(mut about) = dictionary_value_create() else { return };
        for (name, value) in [("type", how.to_string()), ("key", key.to_string()), ("code", format!("Key{key}"))] {
            about.set_string(Some(&string(name)), Some(&string(value)));
        }
        about.set_int(Some(&string("modifiers")), CTRL_AND_SHIFT);
        about.set_int(Some(&string("windowsVirtualKeyCode")), key as i32);
        host.execute_dev_tools_method(0, Some(&string("Input.dispatchKeyEvent")), Some(&mut about));
    }
}

/// Takes what is not in use right now out of memory. A call needs what it has. The browser's own windows are only
/// left out of it while somebody can see one.
fn give_back(browser: &Browser) {
    if CALLS.load(Relaxed) {
        return;
    }
    if let (Some(frame), Some(mut rests)) = (browser.main_frame(), process_message_create(Some(&string(page::REST)))) {
        frame.send_process_message(ProcessId::RENDERER, Some(&mut rests));
    }
    if !rest::is_seen() {
        std::thread::spawn(rest::give_back);
    }
}

/// Throws away everything that Discord's site kept here: the sign-in, what it stored, and what was fetched.
fn forget(id: u32, host: &BrowserHost) {
    let Some(mut site) = dictionary_value_create() else { return };
    site.set_string(Some(&string("origin")), Some(&string(discord().trim_end_matches('/'))));
    site.set_string(Some(&string("storageTypes")), Some(&string("all")));
    let watch = host.add_dev_tools_message_observer(Some(&mut Cleared::new(id)));
    let clears = vec![
        host.execute_dev_tools_method(0, Some(&string("Network.clearBrowserCookies")), None),
        host.execute_dev_tools_method(0, Some(&string("Network.clearBrowserCache")), None),
        host.execute_dev_tools_method(0, Some(&string("Storage.clearDataForOrigin")), Some(&mut site)),
    ];
    GUESTS.with_borrow_mut(|guests| {
        if let Some(guest) = guests.get_mut(&id) {
            (guest.clears, guest.watch) = (clears, watch);
        }
    });
    post_delayed_task(ThreadId::UI, Some(&mut Forgotten::new(id)), FORGETTING);
}

/// Everything is thrown away, or the engine took too long to say so.
fn forgotten(id: u32) {
    let found = GUESTS.with_borrow_mut(|guests| {
        let guest = guests.get_mut(&id)?;
        (guest.clears, guest.watch) = (Vec::new(), None);
        Some((guest.browser.clone()?, std::mem::take(&mut guest.forgets)))
    });
    match found {
        Some((browser, Forgets::Last)) => browser.host().iter().for_each(|host| host.close_browser(1)),
        Some((browser, Forgets::First)) => {
            let _ = std::fs::remove_file(wish());
            browser.main_frame().iter().for_each(|frame| frame.load_url(Some(&string(home()))));
        }
        _ => {}
    }
}

wrap_dev_tools_message_observer! {
    struct Cleared {
        id: u32,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(&self, _browser: Option<&mut Browser>, message: i32, _is_done: i32, _result: Option<&[u8]>) {
            let is_all = GUESTS.with_borrow_mut(|guests| {
                guests.get_mut(&self.id).is_some_and(|guest| {
                    guest.clears.retain(|waiting| *waiting != message);
                    guest.clears.is_empty() && guest.forgets != Forgets::Nothing
                })
            });
            if is_all {
                forgotten(self.id);
            }
        }
    }
}

wrap_task! {
    struct Forgotten {
        id: u32,
    }

    impl Task {
        fn execute(&self) {
            forgotten(self.id);
        }
    }
}

wrap_task! {
    struct Order {
        id: u32,
        words: String,
    }

    impl Task {
        fn execute(&self) {
            let (what, more) = self.words.split_once(' ').unwrap_or((&self.words, ""));
            let known = GUESTS.with_borrow_mut(|guests| {
                let guest = guests.get_mut(&self.id)?;
                match what {
                    "wear" => guest.worn = more.into(),
                    "forget" => guest.forgets = Forgets::Last,
                    _ => {}
                }
                Some(guest.browser.clone())
            });
            let Some(browser) = known else { return };
            let Some(browser) = browser else {
                // The page isn't there yet. When it comes, nobody is waiting for it.
                return if what == "quit" { gone(self.id) };
            };
            let Some(host) = browser.host() else { return };
            match (what, more) {
                ("quit", _) => host.close_browser(1),
                ("reload", _) => browser.reload(),
                ("focus", _) => host.set_focus(1),
                ("wear", style) => browser.main_frame().iter().for_each(|frame| wear(frame, style)),
                ("press", key @ ("M" | "D")) => key.chars().for_each(|key| press(&host, key)),
                ("tidy", _) => rest::clean(&host),
                ("rest", _) => give_back(&browser),
                ("forget", _) => browser.main_frame().iter().for_each(|frame| frame.load_url(Some(&string(BLANK)))),
                ("click", id) if id.parse::<u32>().is_ok() => {
                    if let Some(frame) = browser.main_frame() {
                        frame.execute_java_script(Some(&string(format!("window.kcord?.click({id})"))), None, 0);
                    }
                }
                _ => {}
            }
        }
    }
}

wrap_client! {
    struct Visitor {
        line: Arc<Line>,
    }

    impl Client {
        fn command_handler(&self) -> Option<CommandHandler> {
            Some(Commands::new())
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(Menu::new())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Words::new(self.line.clone()))
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(Downloads::new(self.line.clone()))
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(Leaves::new())
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(Keys::new(self.line.clone()))
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(Life::new(self.line.clone()))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(Load::new(self.line.clone()))
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(Permits::new())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Asks::new(self.line.clone()))
        }
    }
}

wrap_command_handler! {
    struct Commands;

    impl CommandHandler {
        fn on_chrome_command(&self, _browser: Option<&mut Browser>, command: i32, _place: WindowOpenDisposition) -> i32 {
            !COMMANDS.contains(&command) as i32
        }
    }
}

wrap_context_menu_handler! {
    struct Menu;

    impl ContextMenuHandler {
        /// Discord has menus of its own. The browser's is only good for text that is being written.
        fn on_before_context_menu(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, params: Option<&mut ContextMenuParams>, model: Option<&mut MenuModel>) {
            if let (Some(params), Some(model)) = (params, model) {
                if params.is_editable() == 0 {
                    model.clear();
                }
            }
        }
    }
}

wrap_display_handler! {
    struct Words {
        line: Arc<Line>,
    }

    impl DisplayHandler {
        fn on_address_change(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, address: Option<&CefString>) {
            if let (true, Some(address)) = (frame.is_some_and(|frame| frame.is_main() == 1), address.map(CefString::to_string)) {
                let page = address.strip_prefix(&discord()).unwrap_or_default();
                self.line.tell(if page.starts_with("channels") || page.starts_with("app") { "inside" } else { "outside" });
            }
        }

        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, is_full: i32) {
            self.line.tell(&format!("full {is_full}"));
        }

        fn on_console_message(&self, _browser: Option<&mut Browser>, _level: LogSeverity, message: Option<&CefString>, _source: Option<&CefString>, _line: i32) -> i32 {
            match message.map(CefString::to_string).as_deref().and_then(heard) {
                Some("calm 1") => calm(true),
                Some("calm 0") => calm(false),
                Some(words) => self.line.tell(&words.replace(['\n', '\r'], " ")),
                None => {}
            }
            1
        }

        fn on_media_access_change(&self, _browser: Option<&mut Browser>, _sees: i32, hears: i32) {
            CALLS.store(hears == 1, Relaxed);
            self.line.tell(&format!("call {hears}"));
        }
    }
}

wrap_download_handler! {
    struct Downloads {
        line: Arc<Line>,
    }

    impl DownloadHandler {
        fn can_download(&self, _browser: Option<&mut Browser>, _address: Option<&CefString>, _how: Option<&CefString>) -> i32 {
            1
        }

        fn on_before_download(&self, _browser: Option<&mut Browser>, _item: Option<&mut DownloadItem>, name: Option<&CefString>, callback: Option<&mut BeforeDownloadCallback>) -> i32 {
            let place = place_for(&name.map(CefString::to_string).unwrap_or_default());
            if let (Some(callback), Some(place)) = (callback, place) {
                callback.cont(Some(&string(place.to_string_lossy())), 0);
            }
            1
        }

        fn on_download_updated(&self, _browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, _callback: Option<&mut DownloadItemCallback>) {
            if let Some(item) = item.filter(|item| item.is_complete() == 1) {
                self.line.tell(&format!("saved {}", plain(&item.full_path())));
            }
        }
    }
}

wrap_jsdialog_handler! {
    struct Leaves;

    impl JsdialogHandler {
        /// Kcord loads the page again when somebody asked it to. The page's own question would only stand in the way.
        fn on_before_unload_dialog(&self, _browser: Option<&mut Browser>, _text: Option<&CefString>, _is_reload: i32, callback: Option<&mut JsdialogCallback>) -> i32 {
            if let Some(callback) = callback {
                callback.cont(1, None);
            }
            1
        }
    }
}

wrap_keyboard_handler! {
    struct Keys {
        line: Arc<Line>,
    }

    impl KeyboardHandler {
        fn on_pre_key_event(&self, _browser: Option<&mut Browser>, event: Option<&KeyEvent>, _own: Option<&mut sys::MSG>, _is_shortcut: Option<&mut i32>) -> i32 {
            const ALT: u32 = 1 << 3;
            let closes = event.is_some_and(|event| event.windows_key_code == VK_F4.0 as i32 && event.modifiers & ALT != 0 && event.type_ == KeyEventType::RAWKEYDOWN);
            if closes {
                self.line.tell("close");
            }
            closes as i32
        }
    }
}

wrap_life_span_handler! {
    struct Life {
        line: Arc<Line>,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _id: i32,
            address: Option<&CefString>,
            _name: Option<&CefString>,
            _place: WindowOpenDisposition,
            _asked: i32,
            _features: Option<&PopupFeatures>,
            _window: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra: Option<&mut Option<DictionaryValue>>,
            _no_script: Option<&mut i32>,
        ) -> i32 {
            let address = address.map(CefString::to_string).unwrap_or_default();
            // The page fills such an empty window itself, for a call beside the main one.
            if address.is_empty() || address == BLANK {
                return 0;
            }
            self.line.lead_out(&address);
            1
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser.filter(|browser| browser.is_popup() == 0) else { return };
            let Some(host) = browser.host() else { return };
            let is_awaited = GUESTS.with_borrow_mut(|guests| guests.get_mut(&self.line.id).map(|guest| guest.browser = Some(browser.clone())).is_some());
            if !is_awaited {
                return host.close_browser(1);
            }
            let window = host.window_handle().0 as isize;
            VIEW.store(window, Relaxed);
            self.line.tell(&format!("window {window}"));
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if browser.is_none_or(|browser| browser.is_popup() == 0) {
                gone(self.line.id);
            }
        }
    }
}

wrap_load_handler! {
    struct Load {
        line: Arc<Line>,
    }

    impl LoadHandler {
        fn on_load_start(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _how: TransitionType) {
            let Some(frame) = frame.filter(|frame| frame.is_main() == 1 && is_home(&plain(&frame.url()))) else { return };
            frame.execute_java_script(Some(&string(SCRIPT.replace("MARK", mark()).replace("UNTOUCHED", &UNTOUCHED.to_string()))), None, 0);
            let worn = GUESTS.with_borrow(|guests| guests.get(&self.line.id).map(|guest| guest.worn.clone())).unwrap_or_default();
            wear(frame, &worn);
            browser.and_then(|browser| browser.host()).iter().for_each(let_sound);
        }

        fn on_load_end(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _status: i32) {
            let (Some(browser), Some(frame)) = (browser, frame.filter(|frame| frame.is_main() == 1)) else { return };
            let Some(host) = browser.host() else { return };
            if browser.is_popup() == 1 {
                return let_sound(&host);
            }
            let forgets = GUESTS.with_borrow(|guests| guests.get(&self.line.id).is_some_and(|guest| guest.forgets != Forgets::Nothing));
            if forgets && plain(&frame.url()) == BLANK {
                return forget(self.line.id, &host);
            }
            let_sound(&host);
            self.line.tell("there");
        }

        fn on_load_error(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, code: Errorcode, _text: Option<&CefString>, _address: Option<&CefString>) {
            if frame.is_some_and(|frame| frame.is_main() == 1) && code != Errorcode::ABORTED {
                self.line.tell("away");
            }
        }
    }
}

/// Lets Discord's page use the microphone and the camera for good. Asked each time instead, the engine gives it a list
/// without names and numbers, so it can't open what somebody has picked, and nobody hears them.
fn permit(kept: &RequestContext) {
    let page = string(discord());
    for device in [ContentSettingTypes::MEDIASTREAM_MIC, ContentSettingTypes::MEDIASTREAM_CAMERA] {
        kept.set_content_setting(Some(&page), Some(&page), device, ContentSettingValues::ALLOW);
    }
}

wrap_permission_handler! {
    struct Permits;

    impl PermissionHandler {
        /// Discord may use the microphone and the camera. Which screen it may see is asked every time.
        fn on_request_media_access_permission(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, from: Option<&CefString>, what: u32, callback: Option<&mut MediaAccessCallback>) -> i32 {
            const DEVICES: u32 = 1 | 2;
            let (is_own, Some(callback)) = (from.is_some_and(|from| is_home(&from.to_string())), callback) else { return 0 };
            match (is_own, what & !DEVICES) {
                (true, 0) => callback.cont(what),
                (true, _) => return 0,
                (false, _) => callback.cancel(),
            }
            1
        }

        fn on_show_permission_prompt(&self, _browser: Option<&mut Browser>, _id: u64, from: Option<&CefString>, what: u32, callback: Option<&mut PermissionPromptCallback>) -> i32 {
            // The clipboard for pictures that are copied, more than one download, notifications, and keys and the
            // pointer for games in a call. Everything else, such as where the PC is, is nobody's business.
            const NEEDED: u32 = 1 << 4 | 1 << 14 | 1 << 15 | 1 << 16 | 1 << 17;
            if let Some(callback) = callback {
                let may = what & !NEEDED == 0 && from.is_some_and(|from| is_home(&from.to_string()));
                callback.cont(if may { PermissionRequestResult::ACCEPT } else { PermissionRequestResult::DENY });
            }
            1
        }
    }
}

wrap_request_handler! {
    struct Asks {
        line: Arc<Line>,
    }

    impl RequestHandler {
        /// Only Discord's own pages may stand here, and an empty one while a sign-in is being forgotten.
        fn on_before_browse(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, request: Option<&mut Request>, _by_hand: i32, _is_redirect: i32) -> i32 {
            let address = request.map(|request| plain(&request.url())).unwrap_or_default();
            let is_ours = frame.is_none_or(|frame| frame.is_main() == 0) || browser.is_some_and(|browser| browser.is_popup() == 1 && address == BLANK);
            let forgets = || address == BLANK && GUESTS.with_borrow(|guests| guests.get(&self.line.id).is_some_and(|guest| guest.forgets != Forgets::Nothing));
            if is_ours || is_home(&address) || forgets() {
                return 0;
            }
            self.line.lead_out(&address);
            1
        }

        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _navigation: i32,
            _download: i32,
            _initiator: Option<&CefString>,
            _strict: Option<&mut i32>,
        ) -> Option<ResourceRequestHandler> {
            request.is_some_and(|request| is_report(&plain(&request.url()))).then(Reports::new)
        }

        fn on_render_process_terminated(&self, browser: Option<&mut Browser>, _status: TerminationStatus, _code: i32, _why: Option<&CefString>) {
            if let Some(browser) = browser {
                browser.reload();
            }
        }
    }
}

wrap_resource_request_handler! {
    struct Reports;

    impl ResourceRequestHandler {
        fn on_before_resource_load(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _request: Option<&mut Request>, _callback: Option<&mut Callback>) -> ReturnValue {
            ReturnValue::CANCEL
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_stays_out_of_this_folder() {
        for noted in [r#"{"profile":{"last_used":"Kcord"}}"#, r#"{"profile":{"last_used":"Default","last_active_profiles":["Default","Kcord"]}}"#] {
            assert!(was_last(noted.as_bytes()), "{noted}");
        }
        for fine in [r#"{"profile":{"last_used":"Profile 1","last_active_profiles":["Profile 1"],"info_cache":{"Kcord":{}}}}"#, "{}", "", "broken"] {
            assert!(!was_last(fine.as_bytes()), "{fine}");
        }
        assert!(would_open_here(PROFILE) && !would_open_here("Profile 1"));
    }

    #[test]
    fn only_reports_are_kept_in() {
        for report in ["https://discord.com/api/v9/science", "https://discord.com/api/v9/track?a", "https://discord.com/api/v10/metrics/v2", "https://discord.com/error-reporting-proxy/web", "https://o64374.ingest.sentry.io/api/1/envelope/"] {
            assert!(is_report(report), "{report}");
        }
        for needed in ["https://discord.com/api/v9/users/@me/science", "https://discord.com/api/v9/channels/1/messages", "https://discord.com/assets/track.js", "https://cdn.example/sentry.io/"] {
            assert!(!is_report(needed), "{needed}");
        }
    }

    #[test]
    fn only_the_script_is_heard() {
        assert_eq!(heard(&format!("{}colour 5", mark())), Some("colour 5"));
        assert!(heard("colour 5").is_none() && heard(&format!("{}close", mark())).is_none() && heard(&format!("{}key abc", mark())).is_none());
        assert!(mark().len() == 32 && SCRIPT.matches("MARK").count() == 1 && SCRIPT.matches("UNTOUCHED").count() == 1);
    }

    #[test]
    fn only_a_window_with_a_plain_line_is_asked_for() {
        let of = |words: &[&str]| asked(&words.iter().map(|word| word.to_string()).collect::<Vec<_>>()).map(|asked| (asked.parent, asked.line));
        assert_eq!(of(&["--no-first-run", "--discord=4242", "--line=kcord-12-ab3"]), Some((4242, "kcord-12-ab3".into())));
        for other in [&["--discord=4242"][..], &["--discord=x", "--line=a"], &["--discord=1", "--line="], &["--discord=1", r"--line=..\other"], &["https://discord.com/"]] {
            assert!(of(other).is_none(), "{other:?}");
        }
        let meant = |words: &[&str]| is_meant(&words.iter().map(|word| word.to_string()).collect::<Vec<_>>());
        assert!(meant(&["--discord=4242"]) && !meant(&["https://discord.com/", "--line=a"]));
    }

    #[test]
    fn only_discord_is_home() {
        assert!(is_home("https://discord.com/channels/@me"));
        for elsewhere in ["http://discord.com/", "https://discord.com.evil.example/", "https://discord.com@evil.example/", "about:blank"] {
            assert!(!is_home(elsewhere), "{elsewhere}");
        }
    }
}
