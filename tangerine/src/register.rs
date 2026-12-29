//! Tells Windows that Tangerine is a browser, so that it can be chosen for links and pages.

use std::os::windows::process::CommandExt;
use windows::core::HSTRING;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

const CLIENT: &str = r"Software\Clients\StartMenuInternet\Tangerine";
const CLASS: &str = r"Software\Classes\TangerineHTML";
const LIST: &str = r"Software\RegisteredApplications";
const FILES: [&str; 9] = [".htm", ".html", ".mht", ".mhtml", ".pdf", ".shtml", ".svg", ".webp", ".xhtml"];
const LINKS: [&str; 2] = ["http", "https"];

pub fn register(yes: bool) -> bool {
    if yes { add() } else { remove() }.is_ok()
}

fn add() -> std::io::Result<()> {
    let program = std::env::current_exe()?;
    let program = program.to_string_lossy();
    let (icon, open) = (format!("{program},0"), format!("\"{program}\""));
    let able = format!(r"{CLIENT}\Capabilities");
    let set = |key: &str, name: &str, value: &str| {
        let data: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let done = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_SZ.0, Some(data.as_ptr().cast()), data.len() as u32 * 2) };
        done.ok().map_err(std::io::Error::other)
    };
    set(CLIENT, "", "Tangerine")?;
    set(&format!(r"{CLIENT}\DefaultIcon"), "", &icon)?;
    set(&format!(r"{CLIENT}\shell\open\command"), "", &open)?;
    set(&able, "ApplicationName", "Tangerine")?;
    set(&able, "ApplicationDescription", "A light browser that keeps advertising and tracking out")?;
    set(&able, "ApplicationIcon", &icon)?;
    set(&format!(r"{able}\StartMenu"), "StartMenuInternet", "Tangerine")?;
    for file in FILES {
        set(&format!(r"{able}\FileAssociations"), file, "TangerineHTML")?;
        set(&format!(r"Software\Classes\{file}\OpenWithProgids"), "TangerineHTML", "")?;
    }
    for link in LINKS {
        set(&format!(r"{able}\URLAssociations"), link, "TangerineHTML")?;
    }
    set(CLASS, "", "Web page")?;
    set(&format!(r"{CLASS}\DefaultIcon"), "", &icon)?;
    set(&format!(r"{CLASS}\Application"), "ApplicationName", "Tangerine")?;
    set(&format!(r"{CLASS}\Application"), "ApplicationIcon", &icon)?;
    set(&format!(r"{CLASS}\shell\open\command"), "", &format!("{open} --single-argument %1"))?;
    set(LIST, "Tangerine", &able)?;
    open_to_sandbox();
    tell();
    Ok(())
}

/// Lets the processes that are locked in the furthest read the program they are made of. Without this the
/// engine has to give some of them more freedom.
fn open_to_sandbox() {
    const EVERY_APP: [&str; 2] = ["*S-1-15-2-1:(OI)(CI)(RX)", "*S-1-15-2-2:(OI)(CI)(RX)"];
    let _ = std::process::Command::new("icacls.exe").arg(crate::program_folder()).arg("/grant").args(EVERY_APP).arg("/q").creation_flags(CREATE_NO_WINDOW.0).status();
}

fn remove() -> std::io::Result<()> {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(LIST), windows::core::w!("Tangerine"));
        for file in FILES {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(format!(r"Software\Classes\{file}\OpenWithProgids")), windows::core::w!("TangerineHTML"));
        }
        for key in [CLIENT, CLASS] {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
        }
    }
    tell();
    Ok(())
}

fn tell() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}
