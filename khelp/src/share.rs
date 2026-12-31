//! The side that is helped. It shows its screen to one person, who has to have the invitation and the
//! code, and only after a yes.

use crate::news::listen;
use crate::pass;
use windows::core::{Interface, IUnknown, Result, BSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::DesktopSharing::*;

pub struct Share {
    session: IRDPSRAPISharingSession,
    guest: Option<IRDPSRAPIAttendee>,
}

/// So many letters of a name are shown.
const MOST: usize = 40;

impl Share {
    /// Waits for somebody from now on. `window` hears of them. The invitation and the code let them in.
    pub fn open(window: HWND) -> Result<(Self, String, String)> {
        unsafe {
            let session: IRDPSRAPISharingSession = CoCreateInstance(&RDPSession, None, CLSCTX_ALL)?;
            listen(&session.cast::<IUnknown>()?, window)?;
            session.Open()?;
            let code = pass::code().ok_or(windows::Win32::Foundation::E_FAIL)?;
            let invitation = session.Invitations()?.CreateInvitation(&BSTR::from("ksuite"), &BSTR::from("help"), &BSTR::from(&code), 1)?;
            Ok((Self { session, guest: None }, invitation.ConnectionString()?.to_string(), code))
        }
    }

    /// Somebody is at the door. Returns what they call themselves, or nothing if they were sent away.
    pub fn meet(&mut self, guest: IRDPSRAPIAttendee) -> Option<String> {
        unsafe {
            let _ = guest.SetControlLevel(CTRL_LEVEL_NONE);
            if self.guest.is_some() {
                let _ = guest.TerminateConnection();
                return None;
            }
            let name = tidy(&guest.RemoteName().unwrap_or_default().to_string());
            self.guest = Some(guest);
            Some(name)
        }
    }

    pub fn is_guest(&self, id: i32) -> bool {
        self.guest.as_ref().is_some_and(|guest| unsafe { guest.Id() }.is_ok_and(|known| known == id) || id < 0)
    }

    /// Returns whether it is so now.
    pub fn allow(&self, level: CTRL_LEVEL) -> bool {
        self.guest.as_ref().is_some_and(|guest| unsafe { guest.SetControlLevel(level) }.is_ok())
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        unsafe {
            if let Some(guest) = self.guest.take() {
                let _ = guest.SetControlLevel(CTRL_LEVEL_NONE);
                let _ = guest.TerminateConnection();
            }
            let _ = self.session.Close();
        }
    }
}

/// A name comes from the other side, so it may hold anything.
fn tidy(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control() && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')).take(MOST).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() { "Somebody without a name".into() } else { name }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_play_tricks() {
        assert_eq!(tidy(" An\u{202e}na\r\n  B "), "Anna B");
        assert_eq!(tidy("\u{200b}"), "Somebody without a name");
        assert_eq!(tidy(&"x".repeat(400)).len(), MOST);
    }
}
