//! The key that Discord gives this program after signing in. Windows keeps it, locked to this account of Windows.

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Security::Credentials::*;

const PLACE: PCWSTR = w!("Kcord");

/// Never shown, never written anywhere else.
#[derive(Clone)]
pub struct Key(String);

impl Key {
    pub fn new(key: String) -> Self {
        Self(key)
    }

    /// What goes to Discord with every question.
    pub fn show(&self) -> &str {
        &self.0
    }

    pub fn load() -> Option<Self> {
        if crate::home::is_rehearsal() {
            return (!crate::home::is_outside()).then(|| Self("a-key-that-opens-nothing".into()));
        }
        let mut found = std::ptr::null_mut();
        unsafe {
            CredReadW(PLACE, CRED_TYPE_GENERIC, None, &mut found).ok()?;
            let bytes = std::slice::from_raw_parts((*found).CredentialBlob, (*found).CredentialBlobSize as usize).to_vec();
            CredFree(found.cast());
            String::from_utf8(bytes).ok().filter(|key| !key.is_empty()).map(Self)
        }
    }

    pub fn keep(&self) -> bool {
        if crate::home::is_rehearsal() {
            return true;
        }
        let mut bytes = self.0.clone().into_bytes();
        let entry = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(PLACE.0.cast_mut()),
            CredentialBlobSize: bytes.len() as u32,
            CredentialBlob: bytes.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        unsafe { CredWriteW(&entry, 0).is_ok() }
    }

    pub fn forget() {
        if crate::home::is_rehearsal() {
            return;
        }
        let _ = unsafe { CredDeleteW(PLACE, CRED_TYPE_GENERIC, None) };
    }
}
