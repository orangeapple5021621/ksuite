//! Tangerine: a browser with Chromium inside, without what serves only its makers, and with a shield
//! against advertising and tracking. `bootstrap.exe` of the engine starts this library in every process.

mod again;
mod bring;
mod choices;
mod door;
mod guard;
mod home;
mod loading;
mod lock;
mod look;
mod motion;
mod move_in;
mod names;
mod page;
mod register;
mod rest;
mod tabs;
mod text;
mod web;

use cef::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use again::Begin;
use text::*;
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

/// Tells the process of a page where the shield's files are.
const SHIELD: &str = "--shield=";

fn usual_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Tangerine")
}

/// Where everything that belongs to the user lies.
fn home_folder() -> PathBuf {
    std::env::var_os("TANGERINE_HOME").map_or_else(usual_folder, PathBuf::from)
}

/// Whether this is somebody's real browser, and not one for trying things out.
fn is_real() -> bool {
    let full = |folder: PathBuf| folder.canonicalize().unwrap_or(folder);
    full(home_folder()) == full(usual_folder())
}

fn shield_folder() -> PathBuf {
    home_folder().join("Shield")
}

fn program_folder() -> PathBuf {
    std::env::current_exe().ok().and_then(|own| Some(own.parent()?.to_path_buf())).unwrap_or_default()
}

/// Whether Tangerine is not running yet. The mark that tells so lasts as long as this process.
fn is_first() -> bool {
    /// How long the one before may take to end.
    const PATIENCE: Duration = Duration::from_secs(20);
    let name = HSTRING::from(format!("Tangerine {}", home_folder().to_string_lossy().replace('\\', "/")));
    let follows = std::env::args().any(|word| word == bring::SWITCH);
    let began = Instant::now();
    loop {
        let Ok(mark) = (unsafe { CreateMutexW(None, false, &name) }) else { return false };
        if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            return true;
        }
        let _ = unsafe { CloseHandle(mark) };
        if !follows || began.elapsed() > PATIENCE {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// # Safety
/// Called by the engine's own program.
#[no_mangle]
pub unsafe extern "C" fn RunWinMain(instance: sys::HINSTANCE, _line: *const u8, _show: i32, sandbox: *mut u8) -> i32 {
    let first = std::env::args().nth(1).unwrap_or_default();
    match first.as_str() {
        "--shield-update" => return !shield::lists::update(&shield_folder()) as i32,
        "--register" | "--unregister" => return !register::register(first == "--register") as i32,
        _ => {}
    }
    let (door, web) = (door::asked(door::ASKED), web::wanted());
    if door.is_none() && web.is_none() && !std::env::args().any(|argument| argument.starts_with("--type=")) && is_first() {
        let (moves, brings) = (move_in::is_due(), bring::is_due());
        loading::show(moves || brings);
        if moves && !move_in::run() {
            return 0;
        }
        if brings {
            bring::run();
        }
        again::look();
    }
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let main = MainArgs { instance };
    let args = args::Args::from(main);
    // A page may open no files once it runs, so what it needs is opened before that.
    if let Some(folder) = std::env::args().find_map(|argument| argument.strip_prefix(SHIELD).map(PathBuf::from)) {
        page::prepare(&folder);
    }
    let mut app = Tangerine::new();
    let code = execute_process(Some(args.as_main_args()), Some(&mut app), sandbox);
    if code >= 0 {
        return code;
    }
    if let Some(parent) = door {
        return door::run(args.as_main_args(), parent, sandbox);
    }
    if let Some(parent) = web {
        return web::run(args.as_main_args(), parent, sandbox);
    }
    if is_real() {
        // Would write down the keys of every encrypted connection.
        std::env::remove_var("SSLKEYLOGFILE");
    }
    names::take_over();
    guard::prepare();
    motion::begin();
    let data = home_folder().join("User Data");
    let settings = Settings { root_cache_path: string(data.to_string_lossy()), cache_path: string(data.join("Default").to_string_lossy()), ..Default::default() };
    if initialize(Some(args.as_main_args()), Some(&settings), Some(&mut app), sandbox) != 1 {
        return get_exit_code();
    }
    run_message_loop();
    shutdown();
    motion::finish();
    again::keep();
    bring::come_back();
    0
}

/// What the engine offers and nobody asked for: reports, field trials, sales talk and helpers that send
/// what is on the screen to somebody.
/// The first one opens a port, which makes Windows ask about its firewall; calls tell no local address anyway.
const WITHOUT: &str = "WebRtcHideLocalIpsWithMdns,MediaRouter,OptimizationHints,OptimizationGuideModelDownloading,Translate,LensOverlay,LensStandalone,AiModeOmniboxEntryPoint,Glic,Compose,ChromeWhatsNewUI,PrivacySandboxSettings4,BrowsingTopics,Fledge,AttributionReportingCrossAppWeb,InterestFeedV2,NtpDriveModule,SidePanelCompanion,AutofillServerCommunication,NetworkTimeServiceQuerying,AimServerEligibilityEnabled,AimServerRequestOnStartupEnabled,AimServerRequestOnIdentityChangeEnabled,ContextualTasks,HistoryEmbeddings,OptimizationGuideModelExecution,OnDeviceModelExecution,AIPromptAPI,AISummarizationAPI,AIWriterAPI,AIRewriterAPI,AIProofreadingAPI,AIEmbeddingsAPI,AIDecisionModelAPI,Skills,WebUIOmniboxPopup,PreloadTopChromeWebUI";
/// The databases store what pages keep the way current Chromiums do, so that it can be brought along. The last two
/// clean up in tabs soon after they are left, and let those rest that were not looked at for long.
const WITH: &str = "GlobalPrivacyControlApi,GlobalPrivacyControlForce,ParallelDownloading,DomStorageSqliteNewDatabases:DomStorageSqliteNewDatabasesStage/UseSqliteForNewDatabases,IdbSqliteOnDiskRollout:stage/UseSqliteForNewStores,MemoryPurgeInBackground:memory_purge_background_min_delay/15s/memory_purge_background_max_delay/30s,InfiniteTabsFreezing";
/// Locks pages in a second time.
const LOCK: &str = "RendererAppContainer";
const SWITCHES: [&str; 12] = [
    "disable-background-networking",
    "disable-breakpad",
    "disable-client-side-phishing-detection",
    // Google's assistant, and a voice that reads texts aloud after sending them to Google.
    "disable-component-extensions-with-background-pages",
    "disable-component-update",
    "disable-default-apps",
    "disable-domain-reliability",
    "disable-field-trial-config",
    "metrics-recording-only",
    "no-default-browser-check",
    "no-first-run",
    "no-pings",
];

/// Whoever can change a shortcut could steer the browser with these, read along, or take its protection away.
/// Programs that steal sign-ins start browsers with the first one.
const HARMFUL: [&str; 17] = [
    "remote-debugging-port",
    "remote-debugging-pipe",
    "remote-debugging-io-pipes",
    "remote-allow-origins",
    "auto-open-devtools-for-tabs",
    "enable-automation",
    "load-extension",
    "disable-extensions-except",
    "no-sandbox",
    "disable-web-security",
    "disable-site-isolation-trials",
    "allow-running-insecure-content",
    "ignore-certificate-errors",
    "ignore-certificate-errors-spki-list",
    "host-resolver-rules",
    "ssl-key-log-file",
    "log-net-log",
];

fn disarm(line: &CommandLine) {
    HARMFUL.iter().for_each(|switch| line.remove_switch(Some(&string(switch))));
}

/// Leaves out what nobody asked for.
fn tidy(line: &mut CommandLine) {
    for switch in SWITCHES {
        line.append_switch(Some(&string(switch)));
    }
    let with = if lock::is_ready() { format!("{WITH},{LOCK}") } else { WITH.into() };
    for (name, own) in [("disable-features", WITHOUT), ("enable-features", &with)] {
        let given = plain(&line.switch_value(Some(&string(name))));
        let all = if given.is_empty() { own.to_string() } else { format!("{given},{own}") };
        line.append_switch_with_value(Some(&string(name)), Some(&string(all)));
    }
}

wrap_app! {
    pub struct Tangerine;

    impl App {
        fn on_before_command_line_processing(&self, process: Option<&CefString>, line: Option<&mut CommandLine>) {
            if let Some(line) = line.filter(|_| process.is_none_or(|kind| kind.to_string().is_empty())) {
                if is_real() {
                    disarm(line);
                }
                tidy(line);
            }
        }

        fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
            home::register(registrar);
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(Start::new())
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(page::handler())
        }
    }
}

wrap_browser_process_handler! {
    struct Start;

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            if let Some(profile) = request_context_get_global_context() {
                choices::make(&profile);
                look::follow();
                home::open(&profile);
            }
            rest::begin();
            let mut client = self.default_client();
            let begin = request_context_get_global_context().map_or(Begin::NewTab, |profile| again::begin(&profile));
            if tabs::starts_private() {
                return tabs::open_window(None, client.as_mut());
            }
            let asked = tabs::wanted(std::env::args().skip(1));
            let mut first = bring::next();
            match begin {
                Begin::Again if first.is_empty() => {
                    again::settle();
                    if asked.is_none() {
                        return tabs::await_old(client.as_mut());
                    }
                }
                Begin::With(pages) if first.is_empty() => first = pages,
                _ => {}
            }
            let mut all = first.into_iter().chain(asked);
            tabs::open_window(all.next(), client.as_mut());
            tabs::add(all.collect());
        }

        fn on_already_running_app_relaunch(&self, line: Option<&mut CommandLine>, _folder: Option<&CefString>) -> i32 {
            if let Some(line) = line {
                tabs::relaunched(line, self.default_client().as_mut());
            }
            1
        }

        fn on_before_child_process_launch(&self, line: Option<&mut CommandLine>) {
            if let Some(line) = line.filter(|line| plain(&line.switch_value(Some(&string("type")))) == "renderer") {
                line.append_switch_with_value(Some(&string("shield")), Some(&string(shield_folder().to_string_lossy())));
            }
        }

        fn default_client(&self) -> Option<Client> {
            Some(Tab::new())
        }

        fn default_request_context_handler(&self) -> Option<RequestContextHandler> {
            Some(guard::context())
        }
    }
}

wrap_client! {
    struct Tab;

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(tabs::life())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(tabs::load())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(guard::requests())
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(guard::menu())
        }
    }
}
