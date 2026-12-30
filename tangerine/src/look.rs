//! Light or dark like the rest of the suite. Somebody who chooses otherwise in the browser's own settings keeps
//! that until the suite is switched the next time.

use crate::home_folder;
use cef::*;
use kit::settings::{self, Settings};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::{FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_LAST_WRITE};
use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};

/// Follows the suite from now on, also while the browser is open.
pub fn follow() {
    let mut known = Settings::load();
    follow_once();
    std::thread::spawn(move || unsafe {
        let Ok(news) = FindFirstChangeNotificationW(&HSTRING::from(settings::folder().as_os_str()), false, FILE_NOTIFY_CHANGE_LAST_WRITE) else { return };
        while WaitForSingleObject(news, INFINITE).0 == 0 && FindNextChangeNotification(news).is_ok() {
            if known.is_stale() {
                known = Settings::load();
                post_task(ThreadId::UI, Some(&mut Follow::new()));
            }
        }
    });
}

fn follow_once() {
    let note = home_folder().join("User Data").join("Tangerine look");
    let (name, look) = if kit::theme::is_dark() { ("dark", ColorVariant::DARK) } else { ("light", ColorVariant::LIGHT) };
    if std::fs::read_to_string(&note).is_ok_and(|known| known == name) {
        return;
    }
    if let Some(profile) = request_context_get_global_context() {
        // Changing the look forgets the colour of the toolbar.
        let (kind, colour) = (profile.chrome_color_scheme_variant(), profile.chrome_color_scheme_color());
        profile.set_chrome_color_scheme(look, colour);
        profile.set_chrome_color_scheme(kind, colour);
        crate::web::follow(look);
        let _ = std::fs::write(note, name);
    }
}

wrap_task! {
    struct Follow;

    impl Task {
        fn execute(&self) {
            follow_once();
        }
    }
}
