//! Whether Windows' firewall lets others reach this program.

use windows::core::{Result, BSTR, HSTRING, PCWSTR, w};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::NetworkManagement::WindowsFirewall::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

fn own() -> String {
    std::env::current_exe().unwrap_or_default().to_string_lossy().into_owned()
}

/// Without an answer it is taken for open, as asking for rights then would help nobody.
pub fn is_open() -> bool {
    fn ask() -> Result<bool> {
        unsafe {
            let wall: INetFwMgr = CoCreateInstance(&NetFwMgr, None, CLSCTX_INPROC_SERVER)?;
            let (mut allowed, mut restricted) = (VARIANT::default(), VARIANT::default());
            wall.IsPortAllowed(&BSTR::from(own()), NET_FW_IP_VERSION_ANY, 0, &BSTR::new(), NET_FW_IP_PROTOCOL_TCP, &mut allowed, &mut restricted)?;
            bool::try_from(&allowed)
        }
    }
    ask().unwrap_or(true)
}

/// Has the settings of the suite add a rule for this program alone. Windows asks for the rights.
pub fn open() -> bool {
    let Some(settings) = crate::sibling("ksettings.exe") else { return false };
    let (program, words) = (HSTRING::from(settings), HSTRING::from(format!("--admin \"firewall\" \"let in\" \"{}\" \"everywhere\"", own())));
    let mut start = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(words.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut start).is_err() || start.hProcess.is_invalid() {
            return false;
        }
        let mut code = 1;
        WaitForSingleObject(start.hProcess, INFINITE);
        let _ = GetExitCodeProcess(start.hProcess, &mut code);
        let _ = CloseHandle(start.hProcess);
        code == 0
    }
}
