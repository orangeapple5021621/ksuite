//! Keeps Wi-Fi from looking for other networks while somebody plays. Each time it does, the card leaves its channel for
//! a moment and nothing arrives. Windows forgets the wish once the card disconnects or this program ends.

use std::sync::Mutex;
use windows::core::BOOL;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::*;

/// Whoever asked for quiet has to stay connected to Windows for as long as it should last.
struct Quiet(isize);

static NOW: Mutex<Option<Quiet>> = Mutex::new(None);

impl Drop for Quiet {
    fn drop(&mut self) {
        unsafe { WlanCloseHandle(HANDLE(self.0 as *mut _), None) };
    }
}

impl Quiet {
    fn begin() -> Option<Self> {
        let (mut version, mut client) = (0, HANDLE::default());
        (unsafe { WlanOpenHandle(2, None, &mut version, &mut client) } == 0).then_some(Self(client.0 as isize))
    }

    /// Asks every connected card. A new connection knows nothing of what was asked before.
    fn ask(&self) {
        let client = HANDLE(self.0 as *mut _);
        let mut list = std::ptr::null_mut();
        unsafe {
            if WlanEnumInterfaces(client, None, &mut list) != 0 {
                return;
            }
            let cards = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), (*list).dwNumberOfItems as usize);
            for card in cards.iter().filter(|card| card.isState == wlan_interface_state_connected) {
                for (what, value) in [(wlan_intf_opcode_background_scan_enabled, BOOL(0)), (wlan_intf_opcode_media_streaming_mode, BOOL(1))] {
                    WlanSetInterface(client, &card.InterfaceGuid, what, size_of::<BOOL>() as u32, (&raw const value).cast(), None);
                }
            }
            WlanFreeMemory(list.cast());
        }
    }
}

/// To be called again and again while it is wanted.
pub fn keep(is_wanted: bool) {
    let mut now = NOW.lock().unwrap();
    if !is_wanted {
        *now = None;
    } else if let Some(quiet) = now.take().or_else(Quiet::begin) {
        quiet.ask();
        *now = Some(quiet);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_ends_when_nobody_wants_it() {
        keep(true);
        keep(true);
        keep(false);
        assert!(NOW.lock().unwrap().is_none());
    }
}
