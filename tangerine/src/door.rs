//! Discord's own page for signing in, inside the window of Kcord. The password, the question whether somebody is
//! human and the code from the phone stay between the person and Discord; Kcord is told the key at the end.
//! The page runs in a process of its own that keeps nothing and shows nothing but Discord.

use crate::text::*;
use crate::{home, home_folder, tidy};
use cef::*;
use std::io::Write;

pub const ASKED: &str = "--sign-in=";
/// A key is longer than this; anything shorter is no key.
const SHORTEST: usize = 20;
/// Says so once something can be typed.
const LOOK: &str = "(() => { const look = setInterval(() => { if (document.querySelector('input')) { clearInterval(look); setTimeout(() => console.debug('something can be typed'), 120); } }, 60); })()";
const LOOKED: &str = "something can be typed";

/// The window that asked for the page.
pub fn asked(how: &str) -> Option<isize> {
    std::env::args().nth(1)?.strip_prefix(how)?.parse().ok()
}

#[cfg(feature = "rehearse")]
pub fn discord() -> String {
    std::env::var("KCORD_STAGE").map_or("https://discord.com/".into(), |stage| format!("http://{stage}/"))
}

#[cfg(not(feature = "rehearse"))]
pub fn discord() -> String {
    "https://discord.com/".into()
}

/// Kcord hears it through a pipe that nobody else holds. Without Kcord there is nothing left to do.
pub fn tell(what: &str) {
    let mut out = std::io::stdout();
    if writeln!(out, "{what}").and_then(|()| out.flush()).is_err() {
        quit_message_loop();
    }
}

pub fn run(main: &MainArgs, parent: isize, sandbox: *mut u8) -> i32 {
    let settings = Settings { root_cache_path: string(home_folder().to_string_lossy()), ..Default::default() };
    if initialize(Some(main), Some(&settings), Some(&mut Door::new(parent)), sandbox) != 1 {
        return get_exit_code();
    }
    run_message_loop();
    shutdown();
    0
}

wrap_app! {
    struct Door {
        parent: isize,
    }

    impl App {
        fn on_before_command_line_processing(&self, _process: Option<&CefString>, line: Option<&mut CommandLine>) {
            if let Some(line) = line {
                #[cfg(not(feature = "rehearse"))]
                crate::disarm(line);
                tidy(line);
                // Until it is there, the page waits outside of what can be seen.
                line.append_switch(Some(&string("disable-backgrounding-occluded-windows")));
                #[cfg(feature = "rehearse")]
                if let Ok(port) = std::env::var("KCORD_BUG") {
                    line.append_switch_with_value(Some(&string("remote-debugging-port")), Some(&string(port)));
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
            if let (true, Some(profile)) = (kit::theme::is_dark(), request_context_get_global_context()) {
                profile.set_chrome_color_scheme(ColorVariant::DARK, 0);
            }
            let info = WindowInfo { runtime_style: RuntimeStyle::ALLOY, ..Default::default() }.set_as_child(sys::HWND(self.parent as *mut _), &Rect { x: 0, y: -4000, width: 1000, height: 700 });
            browser_host_create_browser(Some(&info), Some(&mut Visitor::new()), Some(&string(format!("{}login", discord()))), Some(&BrowserSettings::default()), None, None);
        }
    }
}

wrap_client! {
    struct Visitor;

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Words::new())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(Life::new())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(Load::new())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Asks::new())
        }
    }
}

wrap_display_handler! {
    struct Words;

    impl DisplayHandler {
        fn on_console_message(&self, browser: Option<&mut Browser>, _level: LogSeverity, message: Option<&CefString>, _source: Option<&CefString>, _line: i32) -> i32 {
            if message.is_some_and(|message| message.to_string() == LOOKED) {
                tell("shown");
                if let Some(host) = browser.and_then(|browser| browser.host()) {
                    host.set_focus(1);
                }
            }
            1
        }
    }
}

wrap_life_span_handler! {
    struct Life;

    impl LifeSpanHandler {
        /// Whatever else is clicked opens in the browser.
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
            if let Some(address) = address.map(CefString::to_string).filter(|address| address.starts_with("https://") && !address.contains(['\n', '\r'])) {
                tell(&format!("open {address}"));
            }
            1
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(host) = browser.and_then(|browser| browser.host()) {
                tell(&format!("window {}", host.window_handle().0 as isize));
            }
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            quit_message_loop();
        }
    }
}

wrap_load_handler! {
    struct Load;

    impl LoadHandler {
        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, _status: i32) {
            if let Some(frame) = frame.filter(|frame| frame.is_main() == 1) {
                tell("there");
                frame.execute_java_script(Some(&string(LOOK)), None, 0);
            }
        }

        fn on_load_error(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, code: Errorcode, _text: Option<&CefString>, _address: Option<&CefString>) {
            if frame.is_some_and(|frame| frame.is_main() == 1) && code != Errorcode::ABORTED {
                tell("away");
            }
        }
    }
}

wrap_request_handler! {
    struct Asks;

    impl RequestHandler {
        /// Only Discord's own pages may stand here.
        fn on_before_browse(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, request: Option<&mut Request>, _by_hand: i32, _is_redirect: i32) -> i32 {
            let is_main = frame.is_some_and(|frame| frame.is_main() == 1);
            (is_main && !request.is_some_and(|request| plain(&request.url()).starts_with(&discord()))) as i32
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
            let is_question = request.is_some_and(|request| plain(&request.url()).starts_with(&format!("{}api/", discord())));
            is_question.then(Key::new)
        }
    }
}

wrap_resource_request_handler! {
    struct Key;

    impl ResourceRequestHandler {
        /// Once somebody is in, the page shows the key with everything it asks of Discord.
        fn on_before_resource_load(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, request: Option<&mut Request>, _callback: Option<&mut Callback>) -> ReturnValue {
            let key = request.map(|request| plain(&request.header_by_name(Some(&string("Authorization"))))).unwrap_or_default();
            if key.len() > SHORTEST && key.bytes().all(|letter| letter.is_ascii_graphic()) {
                tell(&format!("key {key}"));
            }
            ReturnValue::CONTINUE
        }
    }
}
