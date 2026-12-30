//! What happens after a click: the app hears about it, or at least comes to the front. All of this
//! runs in a helper of its own that ends right after.

use crate::running;
use kit::app;
use std::path::Path;
use windows::core::*;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_NODEFAULT, SND_SYNC, SND_SYSTEM};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER};
use windows::Win32::UI::Notifications::INotificationActivationCallback;
use windows::Win32::UI::Shell::{ApplicationActivationManager, IApplicationActivationManager, AO_NONE};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
use windows::UI::Notifications::ToastNotificationManager;

/// `--answer APP WORDS`
pub fn answer(id: &str, words: &str) {
    if id == kit::notices::SUITE {
        return update();
    }
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let is_done = tell(id, words).is_some() || (id.contains('!') && start_packaged(id, words).is_ok());
    if !is_done && !bring_forward(id) {
        if let Some(address) = app::address(id) {
            crate::apps::execute(&address, "open");
        } else if app::can_start(id) {
            crate::apps::execute(&format!(r"shell:AppsFolder\{id}"), "open");
        }
    }
}

/// Brings the new version of the suite right away, while Settings shows how far it is.
fn update() {
    crate::renew(&kit::settings::Settings::load(), "now");
    crate::apps::open("ms-settings:windowsupdate", "open");
}

/// Most apps have a class for this, which Windows starts for them if need be.
fn tell(id: &str, words: &str) -> Option<()> {
    let class = app::activator(id)?;
    let (id, words) = (HSTRING::from(id), HSTRING::from(words));
    unsafe {
        let listener: INotificationActivationCallback = CoCreateInstance(&class, None, CLSCTX_LOCAL_SERVER).ok()?;
        listener.Activate(&id, &words, &[]).ok()
    }
}

fn start_packaged(id: &str, words: &str) -> Result<u32> {
    unsafe {
        let starter: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_INPROC_SERVER)?;
        starter.ActivateApplication(&HSTRING::from(id), &HSTRING::from(words), AO_NONE)
    }
}

/// For apps that only listen while they run, and only to Windows: their window is the best there is.
fn bring_forward(id: &str) -> bool {
    let program = app::program(id).unwrap_or_else(|| id.into());
    let window = running::list().into_iter().find(|task| belongs(&task.program, id, &program));
    window.as_ref().map(|task| kit::window::switch_to(task.window)).is_some()
}

/// `program` is what the app's shortcut starts. Many start an updater there that lies above the real program.
fn belongs(running: &str, id: &str, program: &str) -> bool {
    let (running, program) = (running.to_lowercase(), program.to_lowercase());
    if running == program || running == id.to_lowercase() {
        return true;
    }
    let folder = Path::new(&program).parent().map(|folder| folder.to_string_lossy().into_owned() + "\\").unwrap_or_default();
    let is_updater = program.ends_with(r"\update.exe");
    is_updater && running.starts_with(&folder)
}

/// `--forget APP…`: has Windows clear out what was cleared here.
pub fn forget(apps: &[&str]) {
    if let Ok(history) = ToastNotificationManager::History() {
        apps.iter().for_each(|app| _ = history.ClearWithId(&HSTRING::from(*app)));
    }
}

/// `--sound NAME`: one of the sounds of Windows, as chosen in its sound scheme.
pub fn play(name: &str) {
    let _ = unsafe { PlaySoundW(&HSTRING::from(name), None, SND_ALIAS | SND_SYNC | SND_NODEFAULT | SND_SYSTEM) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_of_an_app_is_found() {
        let updater = r"C:\Users\x\AppData\Local\Talk\Update.exe";
        assert!(belongs(r"C:\Users\x\AppData\Local\Talk\app-1.2\Talk.exe", "com.talk", updater));
        assert!(!belongs(r"C:\Users\x\AppData\Local\Talker\Talker.exe", "com.talk", updater));
        assert!(belongs(r"C:\Tools\a.exe", "maker.a", r"c:\tools\A.exe") && belongs("Maker.App_x!App", "maker.app_x!app", ""));
        assert!(!belongs(r"C:\Tools\b.exe", "maker.a", r"C:\Tools\a.exe") && !belongs(r"C:\Tools\b.exe", "", ""));
    }
}
