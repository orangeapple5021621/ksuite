//! Settings shared between the tray and the renderer, saved in the registry.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::Registry::*;

const KEY: PCWSTR = w!("Software\\kblur");
const THEME: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: PCWSTR = w!("kblur");

pub struct Setting {
    name: PCWSTR,
    value: AtomicU32,
    range: (u32, u32),
}

// `name` only ever points at a string literal.
unsafe impl Sync for Setting {}

pub static ENABLED: Setting =
    Setting { name: w!("Enabled"), value: AtomicU32::new(1), range: (0, 1) };
pub static LENGTH_MS: Setting =
    Setting { name: w!("LengthMs"), value: AtomicU32::new(70), range: (10, 500) };
pub static STRENGTH: Setting =
    Setting { name: w!("StrengthPercent"), value: AtomicU32::new(60), range: (5, 100) };

impl Setting {
    pub fn get(&self) -> u32 {
        self.value.load(Relaxed)
    }

    pub fn set(&self, value: u32) {
        self.value.store(value, Relaxed);
        unsafe {
            let data = &value as *const u32 as *const _;
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, KEY, self.name, REG_DWORD.0, Some(data), 4);
        }
    }

    fn load(&self) {
        let (mut value, mut size) = (0u32, 4u32);
        let data = Some(&mut value as *mut u32 as *mut _);
        let found = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, KEY, self.name, RRF_RT_REG_DWORD, None, data, Some(&mut size))
        };
        if found.is_ok() {
            self.value.store(value.clamp(self.range.0, self.range.1), Relaxed);
        }
    }
}

pub fn load() {
    [&ENABLED, &LENGTH_MS, &STRENGTH].iter().for_each(|s| s.load());
}

pub fn apps_are_dark() -> bool {
    let (mut light, mut size) = (1u32, 4u32);
    let data = Some(&mut light as *mut u32 as *mut _);
    let _ = unsafe { RegGetValueW(HKEY_CURRENT_USER, THEME, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, data, Some(&mut size)) };
    light == 0
}

pub fn starts_with_windows() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn set_starts_with_windows(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME);
        } else if let Ok(exe) = std::env::current_exe() {
            let command = HSTRING::from(format!("\"{}\"", exe.display()));
            let bytes = (command.len() as u32 + 1) * 2;
            let data = Some(command.as_ptr() as *const _);
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, REG_SZ.0, data, bytes);
        }
    }
}
