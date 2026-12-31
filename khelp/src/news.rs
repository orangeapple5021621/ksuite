//! What Windows' library for shared screens has to say, brought to the window it belongs to.

use std::cell::RefCell;
use std::collections::VecDeque;
use windows::core::{implement, IUnknown, Interface, Result, GUID, PCWSTR};
use windows::Win32::Foundation::{E_NOTIMPL, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::*;
use windows::Win32::System::DesktopSharing::*;
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Tells a window that there is news for it.
pub const NEWS: u32 = WM_APP + 1;

#[derive(Clone, Debug)]
pub enum News {
    /// Somebody has the invitation and the right code. They see nothing yet.
    Came(IRDPSRAPIAttendee),
    Left(i32),
    /// They ask for more, or give it back.
    Asks(CTRL_LEVEL),
    /// The other PC took the code of this side.
    Known,
    /// What this side may do there now.
    May(CTRL_LEVEL),
    /// How large the other PC's screen is.
    Size(i32, i32),
    NotReached,
    Over,
}

thread_local!(static HEARD: RefCell<VecDeque<News>> = const { RefCell::new(VecDeque::new()) });

/// The next piece of news. There is one for every message.
pub fn next() -> Option<News> {
    HEARD.with_borrow_mut(VecDeque::pop_front)
}

#[implement(_IRDPSessionEvents)]
struct Listener {
    window: HWND,
}

impl _IRDPSessionEvents_Impl for Listener_Impl {}

impl IDispatch_Impl for Listener_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }

    fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }

    fn GetIDsOfNames(&self, _: *const GUID, _: *const PCWSTR, _: u32, _: u32, _: *mut i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Invoke(&self, id: i32, _: *const GUID, _: u32, _: DISPATCH_FLAGS, told: *const DISPPARAMS, _: *mut VARIANT, _: *mut EXCEPINFO, _: *mut u32) -> Result<()> {
        // The last one comes first.
        let told: Vec<&VARIANT> = unsafe { told.as_ref() }.filter(|told| !told.rgvarg.is_null()).map(|told| unsafe { std::slice::from_raw_parts(told.rgvarg, told.cArgs as usize) }.iter().rev().collect()).unwrap_or_default();
        let who = || told.first().and_then(|first| IDispatch::try_from(*first).ok());
        let number = |at: usize| told.get(at).map(|value| unsafe { &value.Anonymous.Anonymous }).filter(|value| value.vt == VT_I4).map(|value| unsafe { value.Anonymous.lVal });
        let news = match id as u32 {
            DISPID_RDPSRAPI_EVENT_ON_ATTENDEE_CONNECTED => who().and_then(|who| who.cast().ok()).map(News::Came),
            DISPID_RDPSRAPI_EVENT_ON_ATTENDEE_DISCONNECTED => Some(News::Left(who().and_then(|who| unsafe { who.cast::<IRDPSRAPIAttendeeDisconnectInfo>().ok()?.Attendee().ok()?.Id().ok() }).unwrap_or(-1))),
            DISPID_RDPSRAPI_EVENT_ON_CTRLLEVEL_CHANGE_REQUEST => number(1).map(|level| News::Asks(CTRL_LEVEL(level))),
            DISPID_RDPSRAPI_EVENT_ON_VIEWER_AUTHENTICATED => Some(News::Known),
            DISPID_RDPSRAPI_EVENT_ON_SHARED_DESKTOP_SETTINGS_CHANGED => number(0).zip(number(1)).map(|(w, h)| News::Size(w, h)),
            DISPID_RDPSRAPI_EVENT_ON_VIEWER_CONNECTFAILED => Some(News::NotReached),
            DISPID_RDPSRAPI_EVENT_ON_VIEWER_DISCONNECTED => Some(News::Over),
            DISPID_RDPSRAPI_EVENT_ON_ATTENDEE_UPDATE => who().and_then(|who| unsafe { who.cast::<IRDPSRAPIAttendee>().ok()?.ControlLevel().ok() }).map(News::May),
            _ => None,
        };
        #[cfg(feature = "rehearse")]
        eprintln!("{id}: {news:?} {:?}", (0..told.len()).map(&number).collect::<Vec<_>>());
        if let Some(news) = news {
            // The library is still in the middle of something, so the window looks at it later.
            HEARD.with_borrow_mut(|heard| heard.push_back(news));
            let _ = unsafe { PostMessageW(Some(self.window), NEWS, WPARAM(0), LPARAM(0)) };
        }
        Ok(())
    }
}

/// Brings `window` everything that happens with `of`, for as long as that lives.
pub fn listen(of: &IUnknown, window: HWND) -> Result<()> {
    let listener: _IRDPSessionEvents = Listener { window }.into();
    unsafe { of.cast::<IConnectionPointContainer>()?.FindConnectionPoint(&_IRDPSessionEvents::IID)?.Advise(&listener.cast::<IUnknown>()?)? };
    Ok(())
}
