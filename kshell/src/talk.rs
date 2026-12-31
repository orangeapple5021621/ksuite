//! What happens on the PC while somebody gives a talk, instead of `PresentationSettings.exe`.

use crate::{volume, wallpaper};
use kit::registry::{forget, number, set_number, set_text, text, USER};
use kit::talk::{is_on, set_on, wishes, KEY};
use std::cell::Cell;
use std::path::PathBuf;
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};

const WAS_QUIET: &str = "Was quiet";
const WAS_LOUD: &str = "Was loud";
const WAS_SHOWN: &str = "Was shown";

/// `--talk on|off`: remembers how everything was and brings it back afterwards.
pub fn set(on: bool) {
    if on == is_on() {
        return;
    }
    set_on(on);
    if on { begin() } else { end() }
}

fn begin() {
    let wishes = wishes();
    if wishes.is_quiet {
        set_number(KEY, WAS_QUIET, kit::notices::is_quiet() as u32);
        kit::notices::set_quiet(true);
    }
    if let Some(wanted) = wishes.volume {
        let (level, is_muted) = volume::read();
        set_number(KEY, WAS_LOUD, if is_muted { 0 } else { (level * 100.0).round() as u32 });
        volume::set(wanted as f32 / 100.0);
    }
    if wishes.is_plain {
        if let (Some(now), Some(black)) = (wallpaper::now(), black()) {
            set_text(KEY, WAS_SHOWN, &now);
            wallpaper::apply(&black.to_string_lossy());
        }
    }
}

fn end() {
    if let Some(was) = number(USER, KEY, WAS_QUIET) {
        kit::notices::set_quiet(was == 1);
    }
    if let Some(was) = number(USER, KEY, WAS_LOUD) {
        volume::set(was as f32 / 100.0);
    }
    if let Some(was) = text(USER, KEY, WAS_SHOWN) {
        wallpaper::apply(&was);
    }
    [WAS_QUIET, WAS_LOUD, WAS_SHOWN].into_iter().for_each(|name| forget(KEY, name));
}

/// The bar asks for it again and again. Windows forgets the wish once the thread that had it is gone.
pub fn keep_awake() {
    thread_local!(static ASKED: Cell<bool> = const { Cell::new(false) });
    let is_on = is_on();
    if ASKED.replace(is_on) != is_on {
        let wish = if is_on { ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { Default::default() };
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | wish) };
    }
}

/// A black picture, for a desktop that shows nothing.
fn black() -> Option<PathBuf> {
    const SIDE: u32 = 16;
    let size = SIDE * SIDE * 4;
    let numbers = [size + 54, 0, 54, 40, SIDE, SIDE, 1 | 32 << 16, 0, size, 0, 0, 0, 0];
    let head: Vec<u8> = b"BM".iter().copied().chain(numbers.iter().flat_map(|number: &u32| number.to_le_bytes())).collect();
    let file = kit::settings::folder().join("black.bmp");
    std::fs::write(&file, [head, vec![0; size as usize]].concat()).ok().map(|_| file)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_black_picture_is_one() {
        let picture = std::fs::read(super::black().unwrap()).unwrap();
        assert_eq!((picture.len(), &picture[..2], picture[10], picture[28]), (54 + 16 * 16 * 4, &b"BM"[..], 54, 32));
    }

    /// Changes sound and notifications for a moment.
    #[test]
    #[ignore]
    fn everything_comes_back_after_a_talk() {
        use kit::talk::{wish, Wishes};
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        crate::volume::set(0.6);
        kit::notices::set_quiet(false);
        let shown = crate::wallpaper::now();
        wish(Wishes { is_quiet: true, is_plain: true, volume: Some(20) });
        super::set(true);
        assert!(kit::notices::is_quiet() && (crate::volume::read().0 - 0.2).abs() < 0.02);
        assert!(crate::wallpaper::now().unwrap().ends_with("black.bmp"));
        super::set(false);
        assert!(!kit::notices::is_quiet() && (crate::volume::read().0 - 0.6).abs() < 0.02);
        assert_eq!(crate::wallpaper::now(), shown);
        wish(Wishes { is_quiet: true, is_plain: false, volume: None });
    }
}
