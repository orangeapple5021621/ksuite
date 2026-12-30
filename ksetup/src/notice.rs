//! Tells whoever uses this PC that the suite has an update, with a notification like those of any other program.

use crate::renew::RELEASES;
use crate::seal::{self, Version};
use kit::notices::SUITE;
use kit::registry::{forget, set_text, values, USER};
use windows::core::{Result, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

/// The next notification takes the place of the one before.
const TAG: &str = "update";

/// A version waits for its turn.
pub fn waits(version: Version) -> Result<()> {
    // Windows' own notifications could not tell anybody about this button.
    let now = if kit::notices::are_ours() { "<action content='Update now' arguments='now'/>" } else { "" };
    show(&text("K Suite has an update", "comes by itself while you are away.", version, "long", now))
}

/// A version has been installed without anybody watching. `more` is how much it could turn off that nobody was asked about.
pub fn is_here(version: Version, more: usize) -> Result<()> {
    let (what, look) = match more {
        0 => ("is here.".into(), ""),
        _ => (format!("is here. It can turn off {more} more things that Windows does on its own."), "<action content='Have a look' activationType='protocol' arguments='ms-settings:privacy-feedback'/>"),
    };
    show(&text("K Suite was updated", &what, version, "short", look))
}

/// Takes back what is no longer true.
pub fn clear() {
    let _ = ToastNotificationManager::History().and_then(|history| history.ClearWithId(&HSTRING::from(SUITE)));
}

/// Takes the suite out of Windows' list of those that send notifications.
pub fn leave() {
    clear();
    values(USER, &entry()).iter().for_each(|name| forget(&entry(), name));
}

fn entry() -> String {
    format!(r"Software\Classes\AppUserModelId\{SUITE}")
}

fn text(title: &str, what: &str, version: Version, stays: &str, button: &str) -> String {
    let version = seal::named(version);
    format!(
        "<toast duration='{stays}' activationType='protocol' launch='ms-settings:windowsupdate'>\
        <visual><binding template='ToastGeneric'><text>{title}</text><text>Version {version} {what}</text></binding></visual>\
        <actions>{button}<action content='What is new' activationType='protocol' arguments='{RELEASES}/tag/v{version}'/></actions></toast>"
    )
}

fn show(text: &str) -> Result<()> {
    set_text(&entry(), "DisplayName", "K Suite");
    set_text(&entry(), "IconUri", &kit::settings::folder().join("ksetup.exe").to_string_lossy());
    let notice = XmlDocument::new()?;
    notice.LoadXml(&HSTRING::from(text))?;
    let notice = ToastNotification::CreateToastNotification(&notice)?;
    notice.SetTag(&HSTRING::from(TAG))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(SUITE))?.Show(&notice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_can_read_every_notification() {
        for button in ["", "<action content='Update now' arguments='now'/>"] {
            let text = text("K Suite has an update", "is here.", (1, 4, 0), "long", button);
            XmlDocument::new().unwrap().LoadXml(&HSTRING::from(&text)).unwrap();
            assert!(text.contains("Version 1.4.0 is here.") && text.contains("/releases/tag/v1.4.0'"), "{text}");
        }
    }
}
