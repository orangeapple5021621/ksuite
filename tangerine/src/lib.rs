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
mod outside;
mod page;
mod register;
mod rest;
mod tabs;
mod text;
mod turn;
mod web;
mod webgl;

use cef::*;
use std::path::PathBuf;
use text::*;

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
    let words: Vec<String> = std::env::args().skip(1).collect();
    let door = door::asked(door::ASKED);
    let is_part = words.iter().any(|word| word.starts_with("--type="));
    let first = if door.is_none() && !is_part { turn::begin() } else { None };
    if first.is_some() {
        let (moves, brings) = (move_in::is_due(), bring::is_due());
        // Kcord shows that something is coming by itself.
        if !web::is_meant(&words) {
            loading::show(moves || brings);
        }
        if moves && !move_in::run() {
            return 0;
        }
        if brings {
            bring::run();
        }
        web::forget_if_asked();
        again::look();
    }
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    #[cfg(feature = "rehearse")]
    if !is_part {
        windows::Win32::System::Diagnostics::Debug::AddVectoredExceptionHandler(1, Some(on_fault));
    }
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
    match first {
        Some(first) => first.done(),
        // The one that ran has just gone, and this one took its place.
        None => _ = turn::hold(),
    }
    run_message_loop();
    turn::leave();
    shutdown();
    motion::finish();
    again::keep();
    bring::come_back();
    0
}

/// What the engine offers and nobody asked for: reports, field trials, sales talk and helpers that send
/// what is on the screen to somebody.
/// The first one opens a port, which makes Windows ask about its firewall; calls tell no local address anyway. The
/// last two are for Kcord: its messages arrive on time while nobody looks, and no process waits for a page to come.
const WITHOUT: &str = "IntensiveWakeUpThrottling,SpareRendererForSitePerProcess,WebRtcHideLocalIpsWithMdns,MediaRouter,OptimizationHints,OptimizationGuideModelDownloading,Translate,LensOverlay,LensStandalone,AiModeOmniboxEntryPoint,Glic,Compose,ChromeWhatsNewUI,PrivacySandboxSettings4,BrowsingTopics,Fledge,AttributionReportingCrossAppWeb,InterestFeedV2,NtpDriveModule,SidePanelCompanion,AutofillServerCommunication,NetworkTimeServiceQuerying,AimServerEligibilityEnabled,AimServerRequestOnStartupEnabled,AimServerRequestOnIdentityChangeEnabled,ContextualTasks,HistoryEmbeddings,OptimizationGuideModelExecution,OnDeviceModelExecution,AIPromptAPI,AISummarizationAPI,AIWriterAPI,AIRewriterAPI,AIProofreadingAPI,AIEmbeddingsAPI,AIDecisionModelAPI,Skills,WebUIOmniboxPopup,PreloadTopChromeWebUI";
/// The databases store what pages keep the way current Chromiums do, so that it can be brought along. The last two
/// clean up in tabs soon after they are left, and let those rest that were not looked at for long. With the first
/// two the graphics card packs the streams of a call, and looking for cameras needs no process of its own.
const WITH: &str = "WebRtcAV1HWEncode,RunVideoCaptureServiceInBrowserProcess,GlobalPrivacyControlApi,GlobalPrivacyControlForce,ParallelDownloading,DomStorageSqliteNewDatabases:DomStorageSqliteNewDatabasesStage/UseSqliteForNewDatabases,IdbSqliteOnDiskRollout:stage/UseSqliteForNewStores,MemoryPurgeInBackground:memory_purge_background_min_delay/15s/memory_purge_background_max_delay/30s,InfiniteTabsFreezing";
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
    for switch in SWITCHES.iter().chain(webgl::switches()) {
        line.append_switch(Some(&string(switch)));
    }
    let with = if lock::is_ready() { format!("{WITH},{LOCK}") } else { WITH.into() };
    for (name, own) in [("disable-features", WITHOUT), ("enable-features", &with)] {
        let given = plain(&line.switch_value(Some(&string(name))));
        let all = if given.is_empty() { own.to_string() } else { format!("{given},{own}") };
        line.append_switch_with_value(Some(&string(name)), Some(&string(all)));
    }
    let folder = string("profile-directory");
    if web::would_open_here(&plain(&line.switch_value(Some(&folder)))) {
        line.append_switch_with_value(Some(&folder), Some(&string("Default")));
    }
}

/// Switches to try out, as `name=value;;name=value` in `KCORD_TRY`. Features are added to those above.
#[cfg(feature = "rehearse")]
fn try_out(line: &CommandLine) {
    for (name, value) in std::env::var("KCORD_TRY").unwrap_or_default().split(";;").filter_map(|one| one.split_once('=')) {
        let had = if name.ends_with("-features") { plain(&line.switch_value(Some(&string(name)))) + "," } else { String::new() };
        line.append_switch_with_value(Some(&string(name)), Some(&string(had + value)));
    }
    if let Ok(port) = std::env::var("KCORD_BUG") {
        line.append_switch_with_value(Some(&string("remote-debugging-port")), Some(&string(port)));
        // Nobody's real microphone takes part in a rehearsal, unless it is about just that.
        if std::env::var_os("KCORD_REAL_MIC").is_none() {
            line.append_switch(Some(&string("use-fake-device-for-media-stream")));
        }
    }
}

/// Tells where the engine fell over, which it keeps to itself otherwise.
#[cfg(feature = "rehearse")]
unsafe extern "system" fn on_fault(about: *mut windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    use windows::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS};
    let record = &*(*about).ExceptionRecord;
    let code = record.ExceptionCode.0 as u32;
    if code & 0xF000_0000 == 0xC000_0000 || code == 0x8000_0003 {
        let place = |at: usize| {
            let mut module = windows::Win32::Foundation::HMODULE::default();
            let _ = GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, windows::core::PCWSTR(at as *const u16), &mut module);
            let mut name = [0u16; 260];
            let length = GetModuleFileNameW(Some(module), &mut name) as usize;
            let name = String::from_utf16_lossy(&name[..length]);
            format!("{} + {:#x}", name.rsplit('\\').next().unwrap_or_default(), at.wrapping_sub(module.0 as usize))
        };
        eprintln!("fault {code:#x} at {} with {:x?}", place(record.ExceptionAddress as usize), &record.ExceptionInformation[..2]);
        let mut frames = [std::ptr::null_mut(); 40];
        let count = RtlCaptureStackBackTrace(0, &mut frames, None) as usize;
        frames[..count].iter().for_each(|frame| eprintln!("  {}", place(*frame as usize)));
    }
    0
}

/// Does what a start asks for: Kcord's page, or a window with what belongs into it.
fn serve(words: Vec<String>, client: Option<&mut Client>) {
    match web::asked(&words) {
        Some(asked) => web::open(asked),
        // A Kcord from before the engine was shared asks like this, and nobody wants a browser window for it.
        None if web::is_meant(&words) => leave_if_empty(),
        None if tabs::is_empty() => tabs::begin(words, client),
        None => tabs::relaunched(words, client),
    }
}

/// Ends once neither a window nor Kcord's page is left. It looks a moment later, because the engine can only be
/// told to end while it runs, and the first wish comes before that.
fn leave_if_empty() {
    post_task(ThreadId::UI, Some(&mut Leave::new()));
}

wrap_task! {
    struct Leave;

    impl Task {
        fn execute(&self) {
            if tabs::is_empty() && !web::is_open() {
                quit_message_loop();
            }
        }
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
                #[cfg(feature = "rehearse")]
                try_out(line);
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
            web::wake();
            serve(std::env::args().skip(1).collect(), self.default_client().as_mut());
        }

        fn on_already_running_app_relaunch(&self, line: Option<&mut CommandLine>, _folder: Option<&CefString>) -> i32 {
            if let Some(line) = line {
                serve(tabs::words(&plain(&line.command_line_string())), self.default_client().as_mut());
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
