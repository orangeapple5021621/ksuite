//! The memory the soundboard and the plugin share. The plugin makes it, because only programs
//! of Windows itself may put a name where every session can see it.

use crate::ring::Ring;
use std::ops::Deref;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows::core::{w, Result, HSTRING};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL, INVALID_HANDLE_VALUE};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Memory::*;

/// The number changes whenever `Link` does, so an old plugin and a new app never meet.
pub const NAME: &str = "ksuite-mic-1";

#[repr(C)]
#[derive(Default)]
pub struct Link {
    /// 0 while the app is not live, and otherwise a new number every time it checks in.
    live: AtomicU32,
    voice: AtomicU32,
    beats: AtomicU32,
    level: AtomicU32,
    pub ring: Ring,
}

impl Link {
    /// Says how loud the voice should be, or None to leave the microphone exactly as it is.
    /// The plugin forgets this after a few seconds unless it is said again.
    pub fn set_voice(&self, gain: Option<f32>) {
        self.voice.store(gain.unwrap_or(1.0).to_bits(), Relaxed);
        let next = self.live.load(Relaxed).wrapping_add(1).max(1);
        self.live.store(if gain.is_some() { next } else { 0 }, Relaxed);
    }

    pub fn check_in(&self) -> u32 {
        self.live.load(Relaxed)
    }

    pub fn voice(&self) -> Option<f32> {
        let gain = f32::from_bits(self.voice.load(Relaxed));
        (self.live.load(Relaxed) != 0 && gain.is_finite()).then_some(gain)
    }

    /// Called by the plugin for every block of microphone sound.
    pub fn beat(&self, level: f32) {
        self.level.store(level.to_bits(), Relaxed);
        self.beats.fetch_add(1, Relaxed);
    }

    /// Changes for as long as some app is using the microphone.
    pub fn beats(&self) -> u32 {
        self.beats.load(Relaxed)
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Relaxed))
    }
}

/// A `Link` mapped into this program.
pub struct Mapped {
    section: HANDLE,
    link: *const Link,
}

unsafe impl Send for Mapped {}
unsafe impl Sync for Mapped {}

impl Mapped {
    /// Makes the memory, or joins it if another copy of the plugin already did.
    pub fn create(name: &str) -> Result<Self> {
        unsafe {
            let mut rules = PSECURITY_DESCRIPTOR::default();
            // Windows' services and whoever is signed in, and nobody else.
            let text = w!("D:(A;;GA;;;SY)(A;;GA;;;LS)(A;;GA;;;OW)(A;;GRGW;;;IU)S:(ML;;NW;;;ME)");
            ConvertStringSecurityDescriptorToSecurityDescriptorW(text, SDDL_REVISION_1, &mut rules, None)?;
            let access = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: rules.0,
                bInheritHandle: false.into(),
            };
            let make = |name: String| {
                let size = size_of::<Link>() as u32;
                CreateFileMappingW(INVALID_HANDLE_VALUE, Some(&access), PAGE_READWRITE, 0, size, &HSTRING::from(name))
            };
            // Outside Windows' own session only the second name is allowed. Equalizer APO's editor runs there.
            let section = make(format!("Global\\{name}")).or_else(|_| make(name.to_string()));
            LocalFree(Some(HLOCAL(rules.0)));
            Self::map(section?)
        }
    }

    /// Joins the memory if a plugin has made it.
    pub fn open(name: &str) -> Result<Self> {
        let find = |name: String| unsafe { OpenFileMappingW((FILE_MAP_READ | FILE_MAP_WRITE).0, false, &HSTRING::from(name)) };
        Self::map(find(format!("Global\\{name}")).or_else(|_| find(name.to_string()))?)
    }

    fn map(section: HANDLE) -> Result<Self> {
        let view = unsafe { MapViewOfFile(section, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, size_of::<Link>()) };
        if view.Value.is_null() {
            let problem = windows::core::Error::from_thread();
            let _ = unsafe { CloseHandle(section) };
            return Err(problem);
        }
        Ok(Self { section, link: view.Value.cast() })
    }
}

impl Deref for Mapped {
    type Target = Link;

    fn deref(&self) -> &Link {
        unsafe { &*self.link }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.link as *mut _ });
            let _ = CloseHandle(self.section);
        }
    }
}
