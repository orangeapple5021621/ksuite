#![windows_subsystem = "windows"]
//! Stands where a program of Windows stood, under its name, and opens what ours has for it. It is also what
//! addresses such as `ms-settings:display` and files such as `devmgmt.msc` are opened with.

use kpanel::ways::{lead, Way};
use kpanel::{folder, removed};
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::*;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject, INFINITE};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, SW_SHOWNORMAL, MB_ICONINFORMATION};

const SETTINGS: &str = "ksettings.exe";
/// How addresses begin that Settings understands itself.
const LINKS: [&str; 3] = ["ms-settings:", "ms-settings-", "ms-availablenetworks:"];

fn main() {
    let own = std::env::current_exe().map(|own| own.to_string_lossy().into_owned()).unwrap_or_default();
    let mut words: Vec<String> = std::env::args().skip(1).collect();
    let is_named_after_another = !own.to_lowercase().ends_with(r"\kway.exe");
    if words.first().is_some_and(|word| word == "--instead") {
        words.remove(0);
    }
    let target = match (is_named_after_another, words.is_empty()) {
        (true, _) => own,
        (_, true) => return,
        _ => words.remove(0),
    };
    let way = lead(&target, &words);
    // Before anyone has signed in, Windows runs programs with all rights. None of ours may open there.
    if is_windows_itself() {
        if way == Way::Original {
            original(&target, &words);
        }
        return;
    }
    let done = match way {
        _ if LINKS.iter().any(|link| target.starts_with(link)) => show(&target),
        Way::Page(page) => show(page),
        Way::Program(program, words) => start(program, &words),
        Way::Original => false,
    };
    if !done && !original(&target, &words) {
        let text = HSTRING::from("K Suite has nothing for this, and Windows' own program was removed.\n\nIn Settings, under K Suite, you can bring Windows' own screens back.");
        unsafe { MessageBoxW(None, &text, w!("K Suite"), MB_ICONINFORMATION) };
    }
}

fn show(page: &str) -> bool {
    start(SETTINGS, &[page.into()])
}

/// Programs beside this one can be trusted with the rights of an administrator. Those in the user's own folder
/// are started by the desktop, which has no more rights than the user.
fn start(program: &str, words: &[String]) -> bool {
    let (safe, own) = (folder().join(program), PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ksuite").join(program));
    if safe.exists() {
        return wait_for(&safe, words);
    }
    own.exists() && if is_administrator() { through_the_desktop(&own, words).is_ok() } else { wait_for(&own, words) }
}

/// Some programs hand a text to Notepad and go on when it is closed.
fn wait_for(program: &Path, words: &[String]) -> bool {
    let Ok(mut running) = Command::new(program).args(words).spawn() else { return false };
    if program.ends_with("knote.exe") {
        let _ = running.wait();
    }
    true
}

fn original(target: &str, words: &[String]) -> bool {
    let ending = target.split(',').next().unwrap_or_default().rsplit('.').next().unwrap_or_default().to_lowercase();
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into())).join("System32");
    let whole = if target.contains('\\') { target.to_string() } else { system.join(target).to_string_lossy().into_owned() };
    let file = Some(removed(&whole)).filter(|file| file.exists()).unwrap_or(PathBuf::from(&whole));
    let and_words = |first: &[String]| first.iter().chain(words).cloned().collect::<Vec<_>>();
    let path = file.to_string_lossy().into_owned();
    match ending.as_str() {
        "msc" => run(&system.join("mmc.exe"), &and_words(&[path])).is_some(),
        "cpl" => run(&system.join("rundll32.exe"), &and_words(&["shell32.dll,Control_RunDLL".into(), path])).is_some(),
        // Without its own copy this would only start itself again.
        "exe" if removed(&whole).exists() => run(&file, words).map(|running| end_with(*running)).is_some(),
        _ => false,
    }
}

/// Some programs ask for the rights of an administrator, which only the shell can see to.
fn run(program: &Path, words: &[String]) -> Option<Owned<HANDLE>> {
    let words = words.iter().map(|word| if word.contains(' ') { format!("\"{word}\"") } else { word.clone() }).collect::<Vec<_>>().join(" ");
    let (program, words) = (HSTRING::from(program.as_os_str()), HSTRING::from(words));
    let mut start = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(words.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut start).ok()?;
        Some(Owned::new(start.hProcess))
    }
}

/// Scripts wait for a program and ask how it went, so the one in its place has to know, too.
fn end_with(running: HANDLE) {
    let mut code = 0;
    unsafe {
        WaitForSingleObject(running, INFINITE);
        let _ = GetExitCodeProcess(running, &mut code);
    }
    std::process::exit(code as i32)
}

/// Not sure counts as yes.
fn is_windows_itself() -> bool {
    unsafe {
        let (mut token, mut user, mut size) = (Owned::new(HANDLE::default()), [0u64; 16], 0);
        let is_known = OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut *token).is_ok()
            && GetTokenInformation(*token, TokenUser, Some(user.as_mut_ptr().cast()), size_of_val(&user) as u32, &mut size).is_ok();
        let who = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        !is_known || [WinLocalSystemSid, WinLocalServiceSid, WinNetworkServiceSid].iter().any(|service| IsWellKnownSid(who, *service).as_bool())
    }
}

fn is_administrator() -> bool {
    unsafe {
        let (mut token, mut rights, mut size) = (Owned::new(HANDLE::default()), TOKEN_ELEVATION::default(), 0);
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut *token).is_ok()
            && GetTokenInformation(*token, TokenElevation, Some((&raw mut rights).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut size).is_ok()
            && rights.TokenIsElevated != 0
    }
}

fn through_the_desktop(program: &Path, words: &[String]) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let (mut window, nothing) = (0, VARIANT::default());
        let desktop = windows.FindWindowSW(&VARIANT::from(CSIDL_DESKTOP as i32), &nothing, SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH)?;
        let browser: IShellBrowser = desktop.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        let view: IShellFolderViewDual = browser.QueryActiveShellView()?.GetItemObject::<IDispatch>(SVGIO_BACKGROUND)?.cast()?;
        let shell: IShellDispatch2 = view.Application()?.cast()?;
        shell.ShellExecute(&BSTR::from(program.to_string_lossy().as_ref()), &VARIANT::from(words.join(" ").as_str()), &nothing, &nothing, &nothing)
    }
}
