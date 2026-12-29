//! Every settings page worth finding, and where the suite's own Settings covers the same.

pub struct Page {
    pub name: &'static str,
    /// Windows' page, opened as `ms-settings:PAGE`.
    pub windows: &'static str,
    /// The page of `ksettings.exe`, or empty where only Windows has it.
    pub own: &'static str,
}

const fn page(name: &'static str, windows: &'static str, own: &'static str) -> Page {
    Page { name, windows, own }
}

pub const PAGES: [Page; 40] = [
    page("Display settings", "display", "display"),
    page("Night light", "nightlight", "display"),
    page("Sound settings", "sound", "sound"),
    page("Volume mixer", "apps-volume", "sound"),
    page("Notifications", "notifications", "notifications"),
    page("Power settings", "powersleep", "power"),
    page("Storage settings", "storagesense", "storage"),
    page("Clipboard settings", "clipboard", "mouse"),
    page("About this PC", "about", "about"),
    page("Bluetooth & devices", "bluetooth", "devices"),
    page("Printers & scanners", "printers", "devices"),
    page("Mouse settings", "mousetouchpad", "mouse"),
    page("Keyboard settings", "typing", "mouse"),
    page("USB settings", "usb", "devices"),
    page("Network & internet", "network-status", "network"),
    page("Wi-Fi settings", "network-wifi", "network"),
    page("Ethernet settings", "network-ethernet", "network"),
    page("VPN settings", "network-vpn", "network"),
    page("Proxy settings", "network-proxy", "network"),
    page("Personalization", "personalization", "look"),
    page("Background settings", "personalization-background", "wallpaper"),
    page("Colors", "colors", "look"),
    page("Themes", "themes", "look"),
    page("Lock screen settings", "lockscreen", "look"),
    page("Fonts", "fonts", "look"),
    page("Installed apps", "appsfeatures", "apps"),
    page("Default apps", "defaultapps", "apps"),
    page("Startup apps", "startupapps", "apps"),
    page("Your account", "yourinfo", "account"),
    page("Sign-in options", "signinoptions", ""),
    page("Date & time", "dateandtime", "time"),
    page("Language & region", "regionlanguage", "time"),
    page("Game Mode", "gaming-gamemode", "gaming"),
    page("Graphics settings", "display-advancedgraphics", "gaming"),
    page("Accessibility", "easeofaccess", "access"),
    page("Microphone privacy", "privacy-microphone", "privacy"),
    page("Camera privacy", "privacy-webcam", "privacy"),
    page("Windows Update", "windowsupdate", "updates"),
    page("Recovery options", "recovery", "about"),
    page("Developer settings", "developers", "about"),
];

/// The suite's page for a `ms-settings:` address. An address without a page is the front page.
pub fn own(address: &str) -> Option<&'static str> {
    let windows = address.strip_prefix("ms-settings:")?;
    if windows.is_empty() {
        return Some("display");
    }
    PAGES.iter().find(|page| page.windows == windows).map(|page| page.own).filter(|own| !own.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_lead_to_the_own_page_only_where_there_is_one() {
        assert_eq!(own("ms-settings:"), Some("display"));
        assert_eq!(own("ms-settings:typing"), Some("mouse"));
        assert_eq!((own("ms-settings:signinoptions"), own("ms-settings:nothing"), own(r"C:\a.exe")), (None, None, None));
    }
}
