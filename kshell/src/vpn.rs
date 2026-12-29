//! Mullvad's lock in the bar. Mullvad is only asked when the network changes or the lock is
//! clicked, so watching costs nothing.

pub use kit::mullvad::Tunnel;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::{NotifyIpInterfaceChange, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE};
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const CHANGED: u32 = WM_APP + 12;

enum Order {
    Look,
    Toggle,
}

static STATE: AtomicU8 = AtomicU8::new(Tunnel::Unknown as u8);
static ORDERS: Mutex<Option<Sender<Order>>> = Mutex::new(None);

pub fn state() -> Tunnel {
    use Tunnel::*;
    [Unknown, Off, Moving, On, Blocked][STATE.load(Relaxed) as usize]
}

pub fn toggle() {
    order(Order::Toggle);
}

/// Opens Mullvad's own window, for everything beyond on and off.
pub fn open_app() {
    crate::spawn(&["--run", &kit::mullvad::app().to_string_lossy()]);
}

fn order(order: Order) {
    if let Some(orders) = &*ORDERS.lock().unwrap() {
        let _ = orders.send(order);
    }
}

/// Follows Mullvad on a thread of its own and posts `CHANGED` to `target`.
pub fn watch(target: HWND) {
    if !kit::mullvad::is_installed() {
        return;
    }
    let (sender, orders) = channel();
    *ORDERS.lock().unwrap() = Some(sender);
    let target = target.0 as isize;
    let tell = move |state: Tunnel| {
        if STATE.swap(state as u8, Relaxed) != state as u8 {
            let _ = unsafe { PostMessageW(Some(HWND(target as *mut _)), CHANGED, WPARAM(0), LPARAM(0)) };
        }
    };
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
        let mut handle = HANDLE::default();
        let _ = unsafe { NotifyIpInterfaceChange(AF_UNSPEC, Some(network_changed), None, false, &mut handle) };
        let mut now = Tunnel::Unknown;
        let mut wait = Duration::ZERO;
        loop {
            let order = match orders.recv_timeout(wait) {
                Ok(order) => order,
                Err(RecvTimeoutError::Timeout) => Order::Look,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if let Order::Toggle = order {
                tell(Tunnel::Moving);
                // Anything but off can be switched off, also a connection that blocks everything.
                kit::mullvad::connect(now == Tunnel::Off);
            } else {
                // One change of the network comes as a burst of messages.
                std::thread::sleep(Duration::from_millis(200));
                let mut toggle = false;
                while let Ok(order) = orders.try_recv() {
                    toggle |= matches!(order, Order::Toggle);
                }
                if toggle {
                    self::toggle();
                }
            }
            now = kit::mullvad::state();
            tell(now);
            wait = match now {
                Tunnel::Moving => Duration::from_millis(400),
                // Its service can start later than the bar.
                Tunnel::Unknown => Duration::from_secs(15),
                _ => Duration::from_secs(24 * 3600),
            };
        }
    });
}

unsafe extern "system" fn network_changed(_: *const c_void, _: *const MIB_IPINTERFACE_ROW, _: MIB_NOTIFICATION_TYPE) {
    order(Order::Look);
}
