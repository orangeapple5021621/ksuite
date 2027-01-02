//! Windows says when the network changes, and every change of the tunnel is one.

use std::ffi::c_void;
use std::sync::OnceLock;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::{NotifyIpInterfaceChange, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE};
use windows::Win32::Networking::WinSock::AF_UNSPEC;

static TELL: OnceLock<fn()> = OnceLock::new();

/// Has `changed` called whenever the tunnel may be another one, from then on.
pub fn follow(changed: fn()) {
    let _ = TELL.set(changed);
    let mut handle = HANDLE::default();
    let _ = unsafe { NotifyIpInterfaceChange(AF_UNSPEC, Some(network_changed), None, false, &mut handle) };
}

unsafe extern "system" fn network_changed(_: *const c_void, _: *const MIB_IPINTERFACE_ROW, _: MIB_NOTIFICATION_TYPE) {
    TELL.get().into_iter().for_each(|tell| tell());
}

/// Opens Mullvad's own window, for everything beyond on and off.
pub fn open_app() {
    crate::spawn(&["--run", &kit::mullvad::app().to_string_lossy()]);
}
