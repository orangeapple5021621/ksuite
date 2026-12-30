//! Discord's own app inside the window of Kcord, for accounts that Discord only lets in there. Nothing about it is
//! disguised: it is Discord's page in a browser, in the colours that Kcord wants. The browser keeps the sign-in in a folder of its own, tells Kcord
//! about messages and calls, and doesn't let out the page's reports about people.

use crate::door::{asked, discord, tell};
use crate::text::*;
use crate::{home, home_folder, look, rest, tidy};
use cef::*;
use std::cell::RefCell;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_F4;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};

pub const ASKED: &str = "--discord=";
/// Reload, larger, as it was and smaller are the only commands of a browser that make sense here.
const COMMANDS: [i32; 5] = [33002, 33007, 38001, 38002, 38003];
/// What the script in the page may say. Everything else Kcord hears from the browser itself.
const WORDS: [&str; 5] = ["shown", "colour", "light", "notice", "calm"];
/// The graphics card packs streams instead of the processor, and looking for cameras needs no process of its own.
const WITH: &str = "WebRtcAV1HWEncode,RunVideoCaptureServiceInBrowserProcess";
/// Messages arrive on time while the window is away, and no process waits for a second page.
const WITHOUT: &str = "IntensiveWakeUpThrottling,SpareRendererForSitePerProcess";
const DISK: &str = "134217728";
/// Hands notifications to Kcord, puts its colours on, tells the colour of the page's upper edge, when there is something to
/// see, and when nobody would notice fewer pictures a second.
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
})()";

thread_local! {
    /// Only the main thread deals with it.
    static BROWSER: RefCell<Option<Browser>> = const { RefCell::new(None) };
    /// The colours that Kcord wants, for every page that is loaded.
    static WORN: RefCell<String> = const { RefCell::new(String::new()) };
}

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

pub fn run(main: &MainArgs, parent: isize, sandbox: *mut u8) -> i32 {
    let data = home_folder().join("User Data");
    let settings = Settings { root_cache_path: string(data.to_string_lossy()), cache_path: string(data.join("Default").to_string_lossy()), ..Default::default() };
    if initialize(Some(main), Some(&settings), Some(&mut Web::new(parent)), sandbox) != 1 {
        return get_exit_code();
    }
    std::thread::spawn(|| {
        std::io::stdin().lock().lines().map_while(Result::ok).for_each(|line| _ = post_task(ThreadId::UI, Some(&mut Order::new(line))));
        // Without Kcord there is nobody left to show it to.
        post_task(ThreadId::UI, Some(&mut Order::new("quit".into())));
    });
    run_message_loop();
    shutdown();
    0
}

/// The window that asked for it.
pub fn wanted() -> Option<isize> {
    asked(ASKED)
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

/// Links lead to the person's browser. Kcord looks at them once more.
fn lead_out(address: &str) {
    if address.starts_with("https://") || address.starts_with("http://") {
        tell(&format!("open {}", address.replace(['\n', '\r'], "")));
    }
}

/// Puts Kcord's colours on. Whatever could end the text in the script isn't let in.
fn wear(frame: &Frame) {
    let style = WORN.with_borrow(Clone::clone);
    if style.chars().all(|c| c.is_ascii_alphanumeric() || " -:;{}(),.%*/".contains(c)) {
        frame.execute_java_script(Some(&string(format!("window.kcord?.wear('{style}')"))), None, 0);
    }
}

/// Draws thirty pictures a second instead of as many as the screen can show.
fn calm(on: bool) {
    const ALWAYS: i32 = 3;
    let (Some(program), Some(mut value)) = (preference_manager_get_global(), value_create()) else { return };
    value.set_int(if on { ALWAYS } else { 0 });
    program.set_preference(Some(&string("performance_tuning.battery_saver_mode.state")), Some(&mut value), Some(&mut string(" ")));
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

wrap_task! {
    struct Order {
        words: String,
    }

    impl Task {
        fn execute(&self) {
            if let Some(style) = self.words.strip_prefix("wear ") {
                WORN.set(style.into());
            }
            let Some(browser) = BROWSER.with_borrow(Clone::clone) else {
                return if self.words == "quit" { quit_message_loop() };
            };
            let Some(host) = browser.host() else { return };
            match self.words.split_once(' ').unwrap_or((&self.words, "")) {
                ("quit", _) => host.close_browser(1),
                ("reload", _) => browser.reload(),
                ("focus", _) => host.set_focus(1),
                ("wear", _) => browser.main_frame().iter().for_each(wear),
                ("press", key @ ("M" | "D")) => key.chars().for_each(|key| press(&host, key)),
                ("tidy", _) => rest::clean(&host),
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

wrap_app! {
    struct Web {
        parent: isize,
    }

    impl App {
        fn on_before_command_line_processing(&self, _process: Option<&CefString>, line: Option<&mut CommandLine>) {
            let Some(line) = line else { return };
            #[cfg(not(feature = "rehearse"))]
            crate::disarm(line);
            tidy(line);
            for (name, more) in [("enable-features", WITH), ("disable-features", WITHOUT)] {
                let all = format!("{},{more}", plain(&line.switch_value(Some(&string(name)))));
                line.append_switch_with_value(Some(&string(name)), Some(&string(all)));
            }
            // Calls ring without a click before.
            line.append_switch_with_value(Some(&string("autoplay-policy")), Some(&string("no-user-gesture-required")));
            line.append_switch_with_value(Some(&string("disk-cache-size")), Some(&string(DISK)));
            // Switches to try out, as `name=value;;name=value`. Features are added to those above.
            #[cfg(feature = "rehearse")]
            for (name, value) in std::env::var("KCORD_TRY").unwrap_or_default().split(";;").filter_map(|one| one.split_once('=')) {
                let had = if name.ends_with("-features") { plain(&line.switch_value(Some(&string(name)))) + "," } else { String::new() };
                line.append_switch_with_value(Some(&string(name)), Some(&string(had + value)));
            }
            #[cfg(feature = "rehearse")]
            if let Ok(port) = std::env::var("KCORD_BUG") {
                line.append_switch_with_value(Some(&string("remote-debugging-port")), Some(&string(port)));
                // Nobody's real microphone takes part in a rehearsal, unless it is about just that.
                if std::env::var_os("KCORD_REAL_MIC").is_none() {
                    line.append_switch(Some(&string("use-fake-device-for-media-stream")));
                }
            }
        }

        fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
            home::register(registrar);
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(Start::new(self.parent))
        }
    }
}

wrap_browser_process_handler! {
    struct Start {
        parent: isize,
    }

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            look::follow();
            permit();
            // It is written down, and the last time may have ended with it on.
            calm(false);
            // Kcord gives it its place. Until then it is too small to be seen.
            let info = WindowInfo { runtime_style: RuntimeStyle::CHROME, ..Default::default() }.set_as_child(sys::HWND(self.parent as *mut _), &Rect { x: 0, y: 0, width: 1, height: 1 });
            let rules = BrowserSettings { chrome_status_bubble: State::DISABLED, ..Default::default() };
            browser_host_create_browser(Some(&info), Some(&mut Visitor::new()), Some(&string(format!("{}app", discord()))), Some(&rules), None, None);
        }
    }
}

wrap_client! {
    struct Visitor;

    impl Client {
        fn command_handler(&self) -> Option<CommandHandler> {
            Some(Commands::new())
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(Menu::new())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Words::new())
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(Downloads::new())
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(Keys::new())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(Life::new())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(Load::new())
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(Permits::new())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Asks::new())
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
    struct Words;

    impl DisplayHandler {
        fn on_address_change(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, address: Option<&CefString>) {
            if let (true, Some(address)) = (frame.is_some_and(|frame| frame.is_main() == 1), address.map(CefString::to_string)) {
                let page = address.strip_prefix(&discord()).unwrap_or_default();
                tell(if page.starts_with("channels") || page.starts_with("app") { "inside" } else { "outside" });
            }
        }

        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, is_full: i32) {
            tell(&format!("full {is_full}"));
        }

        fn on_console_message(&self, _browser: Option<&mut Browser>, _level: LogSeverity, message: Option<&CefString>, _source: Option<&CefString>, _line: i32) -> i32 {
            match message.map(CefString::to_string).as_deref().and_then(heard) {
                Some("calm 1") => calm(true),
                Some("calm 0") => calm(false),
                Some(words) => tell(&words.replace(['\n', '\r'], " ")),
                None => {}
            }
            1
        }

        fn on_media_access_change(&self, _browser: Option<&mut Browser>, _sees: i32, hears: i32) {
            tell(&format!("call {hears}"));
        }
    }
}

wrap_download_handler! {
    struct Downloads;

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
                tell(&format!("saved {}", plain(&item.full_path())));
            }
        }
    }
}

wrap_keyboard_handler! {
    struct Keys;

    impl KeyboardHandler {
        fn on_pre_key_event(&self, _browser: Option<&mut Browser>, event: Option<&KeyEvent>, _own: Option<&mut sys::MSG>, _is_shortcut: Option<&mut i32>) -> i32 {
            const ALT: u32 = 1 << 3;
            let closes = event.is_some_and(|event| event.windows_key_code == VK_F4.0 as i32 && event.modifiers & ALT != 0 && event.type_ == KeyEventType::RAWKEYDOWN);
            if closes {
                tell("close");
            }
            closes as i32
        }
    }
}

wrap_life_span_handler! {
    struct Life;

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
            if address.is_empty() || address == "about:blank" {
                return 0;
            }
            lead_out(&address);
            1
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser.filter(|browser| browser.is_popup() == 0) {
                if let Some(host) = browser.host() {
                    tell(&format!("window {}", host.window_handle().0 as isize));
                }
                BROWSER.set(Some(browser.clone()));
            }
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if browser.is_none_or(|browser| browser.is_popup() == 0) {
                BROWSER.set(None);
                quit_message_loop();
            }
        }
    }
}

wrap_load_handler! {
    struct Load;

    impl LoadHandler {
        fn on_load_start(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, _how: TransitionType) {
            if let Some(frame) = frame.filter(|frame| frame.is_main() == 1 && is_home(&plain(&frame.url()))) {
                frame.execute_java_script(Some(&string(SCRIPT.replace("MARK", mark()))), None, 0);
                wear(frame);
            }
        }

        fn on_load_end(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _status: i32) {
            if frame.is_some_and(|frame| frame.is_main() == 1) && browser.is_some_and(|browser| browser.is_popup() == 0) {
                tell("there");
            }
        }

        fn on_load_error(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, code: Errorcode, _text: Option<&CefString>, _address: Option<&CefString>) {
            if frame.is_some_and(|frame| frame.is_main() == 1) && code != Errorcode::ABORTED {
                tell("away");
            }
        }
    }
}

/// Lets Discord's page use the microphone and the camera for good. Asked each time instead, the engine gives it a list
/// without names and numbers, so it can't open what somebody has picked, and nobody hears them.
fn permit() {
    let Some(context) = request_context_get_global_context() else { return };
    let page = string(discord());
    for device in [ContentSettingTypes::MEDIASTREAM_MIC, ContentSettingTypes::MEDIASTREAM_CAMERA] {
        context.set_content_setting(Some(&page), Some(&page), device, ContentSettingValues::ALLOW);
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
    struct Asks;

    impl RequestHandler {
        /// Only Discord's own pages may stand here.
        fn on_before_browse(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, request: Option<&mut Request>, _by_hand: i32, _is_redirect: i32) -> i32 {
            let address = request.map(|request| plain(&request.url())).unwrap_or_default();
            let is_ours = frame.is_none_or(|frame| frame.is_main() == 0) || browser.is_some_and(|browser| browser.is_popup() == 1 && address == "about:blank");
            if is_ours || is_home(&address) {
                return 0;
            }
            lead_out(&address);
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
        assert!(mark().len() == 32 && SCRIPT.matches("MARK").count() == 1);
    }

    #[test]
    fn only_discord_is_home() {
        assert!(is_home("https://discord.com/channels/@me"));
        for elsewhere in ["http://discord.com/", "https://discord.com.evil.example/", "https://discord.com@evil.example/", "about:blank"] {
            assert!(!is_home(elsewhere), "{elsewhere}");
        }
    }
}
